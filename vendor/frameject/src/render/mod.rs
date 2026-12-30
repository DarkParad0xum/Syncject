//! Zeichnet egui auf der CPU in einen BGRA-Puffer, ohne Grafikkarte.
//!
//! Herkunft: Rasterung aus `egui_software_backend` 0.0.3 von DGriffin91
//! (<https://github.com/DGriffin91/egui_software_backend>), lizenziert unter MIT oder Apache-2.0,
//! Lizenztexte in `LICENSE-MIT` und `LICENSE-APACHE` neben dieser Datei. Übernommen und auf egui 0.38
//! angepasst: nur BGRA, ein Thread, ohne winit-Runner, Statistik und NEON. Paint-Callbacks und
//! `Primitive::Clear` werden übersprungen. Geändert gegenüber dem Original: schmutzige Kacheln
//! ergeben sich aus der Folge der Primitive (erkennt auch Entfernen und neue Reihenfolge), Ausschnitte
//! werden auch aufs Bild beschnitten und mit ihrer Lage gehasht, eine ganz ersetzte Textur rastert
//! ihre Primitive neu, und der Weg ohne Cache rastert wie der Cache je Primitiv.
//!
//! Ablauf mit Kachel-Cache: Jedes `ClippedPrimitive` wird einmal in einen eigenen Puffer gerastert
//! und über einen Hash wiedererkannt. Die Leinwand setzt sich in Kacheln zu 64 x 64 Pixeln aus diesen
//! Puffern zusammen, neu zusammengesetzt werden nur Kacheln, deren Folge von Primitiven sich geändert
//! hat. Nur diese Kacheln wandern in den Zielpuffer.

use std::collections::HashMap;

use egui::{Color32, Mesh, Pos2, Rect, Vec2, vec2};

use self::{
    color::{AvailableImpl, SelectedImpl, dispatch_simd_impl, swizzle_rgba_bgra},
    egui_texture::EguiTexture,
    hash::Hash64,
    mesh::{draw_egui_mesh, egui_orient2df},
};

mod color;
mod egui_texture;
mod hash;
mod math;
mod mesh;
mod raster;

const TILE_SIZE: usize = 64;

/// Farbe des Zielpuffers, wo egui nichts zeichnet: deckendes Schwarz in BGRA.
const BACKGROUND: [u8; 4] = [0, 0, 0, 255];

/// Bild im Speicher, BGRA, Zeile für Zeile, wie es GDI erwartet.
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
    /// Neu angelegt oder in der Größe geändert: der nächste `Renderer::render` überträgt alles.
    needs_full_redraw: bool,
}

impl Frame {
    pub fn new(width: usize, height: usize) -> Frame {
        Frame { width, height, pixels: vec![BACKGROUND; width * height], needs_full_redraw: true }
    }

    /// Neue Größe, Inhalt danach Hintergrund, bis der nächste `Renderer::render` alles neu zeichnet.
    /// Bei gleicher Größe bleibt der Inhalt, denn der Renderer zeichnet dann nur Geändertes.
    pub fn resize(&mut self, width: usize, height: usize) {
        if width == self.width && height == self.height {
            return;
        }
        self.width = width;
        self.height = height;
        self.pixels.clear();
        self.pixels.resize(width * height, BACKGROUND);
        self.needs_full_redraw = true;
    }
}

/// Puffer als `egui::ColorImage` (RGBA, deckend), etwa für Bildschirmfotos.
pub fn to_color_image(frame: &Frame) -> egui::ColorImage {
    let pixels = frame.pixels.iter().map(|p| Color32::from_rgba_premultiplied(p[2], p[1], p[0], p[3])).collect();
    egui::ColorImage::new([frame.width, frame.height], pixels)
}

/// Rasterer für egui mit Kachel-Cache. Hält die Texturen und die gerasterten Primitive zwischen
/// den Bildern. Ein neuer oder in der Größe geänderter `Frame` bekommt beim nächsten Bild alles.
pub struct Renderer {
    textures: HashMap<egui::TextureId, EguiTexture>,
    cached_primitives: HashMap<u64, CachedPrimitive>,
    tiles_dim: [usize; 2],
    /// Je Kachel: muss neu zusammengesetzt und übertragen werden.
    dirty_tiles: Vec<bool>,
    /// Je Kachel: Hash über die Folge der Primitive darauf, aus dem letzten Bild.
    tile_signatures: Vec<u64>,
    canvas: Canvas,
    simd_impl: AvailableImpl,
    cache_enabled: bool,
    unsupported_reported: bool,
    /// Ausgabe vormultipliziert mit Alpha (Layered Window) statt deckend (GDI-Fenster).
    keep_alpha: bool,
}

impl Default for Renderer {
    fn default() -> Renderer {
        Renderer::new()
    }
}

impl Renderer {
    /// Ausgabe in BGRA, Kachel-Cache an.
    pub fn new() -> Renderer {
        Renderer {
            textures: HashMap::new(),
            cached_primitives: HashMap::new(),
            tiles_dim: [0, 0],
            dirty_tiles: Vec::new(),
            tile_signatures: Vec::new(),
            canvas: Canvas::default(),
            simd_impl: AvailableImpl::default(),
            cache_enabled: true,
            unsupported_reported: false,
            keep_alpha: false,
        }
    }

    /// Wie [`Renderer::new`], leere und halbdurchsichtige Stellen bleiben aber vormultipliziert
    /// durchsichtig (für ein Layered Window).
    pub fn with_alpha() -> Renderer {
        Renderer { keep_alpha: true, ..Renderer::new() }
    }

    /// Übernimmt die Texturen von `other`, für ein weiteres Fenster am selben egui-Kontext: egui
    /// schickt jede Textur nur einmal.
    pub fn sharing_textures(self, other: &Renderer) -> Renderer {
        Renderer { textures: other.textures.clone(), ..self }
    }

    /// Texturänderungen übernehmen, ohne zu zeichnen (aus dem Durchlauf eines anderen Fensters).
    pub fn apply_textures(&mut self, delta: &egui::TexturesDelta) {
        self.set_textures(delta);
        self.free_textures(delta);
    }

    /// Zeichnet `prims` in `target` und gibt das geänderte Rechteck in Pixeln zurück, `None` wenn
    /// sich nichts geändert hat. Nach einem Größenwechsel ist es das ganze Bild. `delta` leert der
    /// Aufrufer danach selbst (`clear`), egui 0.38 prüft das beim Verwerfen.
    pub fn render(
        &mut self,
        target: &mut Frame,
        prims: &[egui::ClippedPrimitive],
        delta: &egui::TexturesDelta,
        pixels_per_point: f32,
    ) -> Option<Rect> {
        assert_eq!(target.pixels.len(), target.width * target.height, "Frame passt nicht zu seiner Größe");
        self.report_unsupported(prims);
        self.set_textures(delta);
        let changed = if target.width == 0 || target.height == 0 || pixels_per_point <= 0.0 {
            // Nichts zu sehen (minimiert): Cache und Leinwand freigeben, danach beginnt alles neu.
            self.cached_primitives.clear();
            self.tile_signatures.clear();
            self.canvas.resize(0, 0);
            None
        } else if self.cache_enabled {
            self.render_cached(target, prims, pixels_per_point)
        } else {
            self.render_direct(target, prims, pixels_per_point)
        };
        self.free_textures(delta);
        changed
    }

    /// Paint-Callbacks (eigener GPU-Code) und `Primitive::Clear` nutzt keines der Programme. Sie werden
    /// übersprungen, gemeldet wird das nur beim ersten Mal.
    fn report_unsupported(&mut self, prims: &[egui::ClippedPrimitive]) {
        if self.unsupported_reported {
            return;
        }
        if prims.iter().any(|p| !matches!(p.primitive, egui::epaint::Primitive::Mesh(_))) {
            eprintln!("Renderer: Paint-Callbacks und Primitive::Clear werden auf der CPU nicht gezeichnet");
            self.unsupported_reported = true;
        }
    }

    fn render_cached(&mut self, target: &mut Frame, prims: &[egui::ClippedPrimitive], pixels_per_point: f32) -> Option<Rect> {
        let (width, height) = (target.width, target.height);
        let resized = self.canvas.resize(width, height);
        if resized {
            self.cached_primitives.clear();
            self.tile_signatures.clear();
        }
        // Ein frischer oder geänderter Frame kennt nichts vom letzten Bild: alle Kacheln übertragen.
        let fresh_frame = std::mem::take(&mut target.needs_full_redraw);
        let redraw_everything = resized || fresh_frame;
        self.tiles_dim = [width.div_ceil(TILE_SIZE), height.div_ceil(TILE_SIZE)];
        for prim in self.cached_primitives.values_mut() {
            prim.seen_this_frame = false;
            prim.rendered_this_frame = false;
        }

        self.render_prims_to_cache(prims, pixels_per_point, vec2(width as f32, height as f32));
        self.cached_primitives.retain(|_hash, prim| prim.seen_this_frame);
        self.update_dirty_tiles(redraw_everything);
        self.update_canvas_from_cached();
        self.copy_dirty_tiles(target)
    }

    /// Ohne Cache: jedes Primitiv frisch rastern und der Reihe nach übereinanderlegen, alles
    /// übertragen. Rastert wie der Cache in einen eigenen Puffer je Primitiv, denn 8 Bit mischen ist
    /// nicht assoziativ: so prüfen die Tests Cache und Teil-Neuzeichnen pixelgenau dagegen.
    fn render_direct(&mut self, target: &mut Frame, prims: &[egui::ClippedPrimitive], pixels_per_point: f32) -> Option<Rect> {
        let (width, height) = (target.width, target.height);
        target.needs_full_redraw = false;
        let mut data = vec![[0u8; 4]; width * height];
        let mut canvas = BufferMutRef { data: &mut data, width, height };
        for (z_order, clipped) in prims.iter().enumerate() {
            let Some(prepared) = PreparedPrimitive::new(clipped, pixels_per_point, vec2(width as f32, height as f32)) else {
                continue;
            };
            let Some(prim) = self.rasterize(&prepared, z_order) else { continue };
            dispatch_simd_impl!(self.simd_impl, |simd_impl| {
                for y in 0..prim.height {
                    let src_row = &prim.buffer[y * prim.width..(y + 1) * prim.width];
                    simd_impl.egui_blend_u8_slice(src_row, canvas.get_mut_span(prim.min_x, prim.min_x + prim.width, prim.min_y + y));
                }
            });
        }
        for (dst, src) in target.pixels.iter_mut().zip(&data) {
            *dst = if self.keep_alpha { *src } else { opaque(*src) };
        }
        Some(Rect::from_min_size(Pos2::ZERO, vec2(width as f32, height as f32)))
    }

    fn render_prims_to_cache(&mut self, paint_jobs: &[egui::ClippedPrimitive], pixels_per_point: f32, target_size: Vec2) {
        for (z_order, clipped) in paint_jobs.iter().enumerate() {
            let Some(prepared) = PreparedPrimitive::new(clipped, pixels_per_point, target_size) else { continue };
            let hash = prepared.hash();
            if let Some(cached) = self.cached_primitives.get_mut(&hash) {
                cached.seen_this_frame = true;
                cached.z_order = z_order;
                continue;
            }
            let Some(mut prim) = self.rasterize(&prepared, z_order) else { continue };
            prim.update_occupied_tiles(self.tiles_dim[0], self.tiles_dim[1]);
            self.cached_primitives.insert(hash, prim);
        }
    }

    /// Rastert ein Primitiv in einen eigenen, durchsichtigen Puffer von der Größe seines Ausschnitts.
    fn rasterize(&self, prepared: &PreparedPrimitive, z_order: usize) -> Option<CachedPrimitive> {
        let PreparedPrimitive { mesh, cropped_min, cropped_max } = prepared;
        let min_x = cropped_min.x as usize;
        let min_y = cropped_min.y as usize;
        let width = (cropped_max.x.ceil() as usize).saturating_sub(min_x);
        let height = (cropped_max.y.ceil() as usize).saturating_sub(min_y);
        // Größer als das Bild wird der Ausschnitt nie (`PreparedPrimitive::new`)
        if width == 0 || height == 0 {
            return None;
        }

        let mut prim = CachedPrimitive::new(min_x, min_y, width, height, z_order, mesh.texture_id);
        let mut buffer = BufferMutRef { data: &mut prim.buffer, width, height };
        let offset = -vec2(cropped_min.x.floor(), cropped_min.y.floor());
        let clip = prepared.local_clip();
        if width > 4096 || height > 4096 {
            draw_egui_mesh::<2>(self.simd_impl, &self.textures, &mut buffer, &clip, mesh, offset, true, true);
        } else {
            draw_egui_mesh::<8>(self.simd_impl, &self.textures, &mut buffer, &clip, mesh, offset, true, true);
        }
        Some(prim)
    }

    /// Eine Kachel ist schmutzig, wenn sich die Folge der Primitive darauf geändert hat (neu, weg,
    /// andere Reihenfolge) oder eines davon in diesem Bild neu gerastert wurde.
    fn update_dirty_tiles(&mut self, redraw_everything: bool) {
        let tile_count = self.tiles_dim[0] * self.tiles_dim[1];
        let mut signatures = vec![Hash64::new_fnv(); tile_count];
        self.dirty_tiles.clear();
        self.dirty_tiles.resize(tile_count, redraw_everything);

        let mut sorted = self.cached_primitives.iter().collect::<Vec<_>>();
        sorted.sort_unstable_by_key(|(_, prim)| prim.z_order);
        for (hash, prim) in sorted {
            for tile in &prim.occupied_tiles {
                let idx = tile[0] as usize + tile[1] as usize * self.tiles_dim[0];
                signatures[idx].hash_wrap(*hash as u32);
                signatures[idx].hash_wrap((*hash >> 32) as u32);
                if prim.rendered_this_frame {
                    self.dirty_tiles[idx] = true;
                }
            }
        }

        let signatures = signatures.iter().map(Hash64::finalize).collect::<Vec<_>>();
        if self.tile_signatures.len() == tile_count {
            for ((dirty, new), old) in self.dirty_tiles.iter_mut().zip(&signatures).zip(&self.tile_signatures) {
                *dirty |= new != old;
            }
        } else {
            self.dirty_tiles.fill(true);
        }
        self.tile_signatures = signatures;
    }

    fn update_canvas_from_cached(&mut self) {
        if !self.dirty_tiles.contains(&true) {
            return;
        }
        let mut sorted_prim_cache = self.cached_primitives.values().collect::<Vec<_>>();
        sorted_prim_cache.sort_unstable_by_key(|prim| prim.z_order);

        let mut canvas = BufferMutRef { data: &mut self.canvas.data, width: self.canvas.width, height: self.canvas.height };
        for (tile_idx, _) in self.dirty_tiles.iter().enumerate().filter(|(_, dirty)| **dirty) {
            let tile_x = tile_idx % self.tiles_dim[0];
            let tile_y = tile_idx / self.tiles_dim[0];
            update_canvas_tile(self.simd_impl, &sorted_prim_cache, &mut canvas, tile_x, tile_y);
        }
    }

    /// Überträgt die schmutzigen Kacheln deckend in `target`, gibt deren umschließendes Rechteck zurück.
    fn copy_dirty_tiles(&self, target: &mut Frame) -> Option<Rect> {
        let width = self.canvas.width;
        let mut changed: Option<Rect> = None;
        for (tile_idx, _) in self.dirty_tiles.iter().enumerate().filter(|(_, dirty)| **dirty) {
            let x_start = (tile_idx % self.tiles_dim[0]) * TILE_SIZE;
            let y_start = (tile_idx / self.tiles_dim[0]) * TILE_SIZE;
            let x_end = (x_start + TILE_SIZE).min(width);
            let y_end = (y_start + TILE_SIZE).min(self.canvas.height);
            for y in y_start..y_end {
                let range = y * width + x_start..y * width + x_end;
                for (dst, src) in target.pixels[range.clone()].iter_mut().zip(&self.canvas.data[range]) {
                    *dst = if self.keep_alpha { *src } else { opaque(*src) };
                }
            }
            let tile = Rect::from_min_max(
                Pos2::new(x_start as f32, y_start as f32),
                Pos2::new(x_end as f32, y_end as f32),
            );
            changed = Some(changed.map_or(tile, |r| r.union(tile)));
        }
        changed
    }

    fn set_textures(&mut self, textures_delta: &egui::TexturesDelta) {
        for (id, deltas) in &textures_delta.set {
            for delta in deltas {
                self.set_texture(*id, delta);
            }
        }
    }

    fn set_texture(&mut self, id: egui::TextureId, delta: &egui::epaint::ImageDelta) {
        let egui::ImageData::Color(image) = &delta.image;
        let pixels = image.pixels();
        let size = image.resolution();
        if let Some(pos) = delta.pos {
            if let Some(texture) = self.textures.get_mut(&id) {
                for y in 0..size[1] {
                    for x in 0..size[0] {
                        let src_pos = x + y * size[0];
                        let dest_pos = (x + pos[0]) + (y + pos[1]) * texture.width;
                        texture.data[dest_pos] = swizzle_rgba_bgra(pixels[src_pos].to_array());
                    }
                }
            }
        } else {
            // Ganz ersetzt: was aus der alten Textur gerastert wurde, ist veraltet.
            if self.textures.contains_key(&id) {
                self.cached_primitives.retain(|_hash, prim| prim.texture_id != id);
            }
            self.textures.insert(id, EguiTexture::new(delta.options, size, pixels));
        }
    }

    fn free_textures(&mut self, textures_delta: &egui::TexturesDelta) {
        for free in &textures_delta.free {
            self.textures.remove(free);
        }
    }
}

/// Ein `ClippedPrimitive` in Pixeln, beschnitten auf Clip-Rechteck und Bild.
struct PreparedPrimitive {
    mesh: Mesh,
    cropped_min: Vec2,
    cropped_max: Vec2,
}

impl PreparedPrimitive {
    /// `None` für Leeres, Unsichtbares und alles außer Dreiecksnetzen.
    fn new(clipped: &egui::ClippedPrimitive, pixels_per_point: f32, target_size: Vec2) -> Option<PreparedPrimitive> {
        let egui::epaint::Primitive::Mesh(input_mesh) = &clipped.primitive else { return None };
        if input_mesh.vertices.is_empty() || input_mesh.indices.is_empty() {
            return None;
        }
        let clip_min = clipped.clip_rect.min.to_vec2() * pixels_per_point;
        let clip_max = clipped.clip_rect.max.to_vec2() * pixels_per_point;
        let (mesh, mesh_min, mesh_max) = prepare_px_mesh(pixels_per_point, input_mesh);
        // Auch auf das Bild beschneiden: Teile außerhalb belegen sonst nur Speicher.
        let cropped_min = mesh_min.max(clip_min).max(Vec2::ZERO);
        let cropped_max = mesh_max.min(clip_max).min(target_size);
        if cropped_max.x <= cropped_min.x || cropped_max.y <= cropped_min.y {
            return None;
        }
        Some(PreparedPrimitive { mesh, cropped_min, cropped_max })
    }

    /// Clip-Rechteck im eigenen Puffer.
    fn local_clip(&self) -> Rect {
        Rect { min: Pos2::ZERO, max: (self.cropped_max - self.cropped_min).to_pos2() + Vec2::splat(0.5) }
    }

    /// Erkennt dasselbe Primitiv im nächsten Bild wieder.
    fn hash(&self) -> u64 {
        let mut hasher = Hash64::new_fnv();
        // Mit der Lage des Ausschnitts: gleiches Netz, verschobener Clip ist ein anderes Bild.
        let local_clip = self.local_clip();
        hasher.hash_wrap(self.cropped_min.x.to_bits());
        hasher.hash_wrap(self.cropped_min.y.to_bits());
        hasher.hash_wrap(local_clip.max.x.to_bits());
        hasher.hash_wrap(local_clip.max.y.to_bits());
        hasher.hash_wrap(match self.mesh.texture_id {
            egui::TextureId::Managed(id) => id as u32,
            egui::TextureId::User(id) => id as u32 + 9358476,
        });
        for ind in &self.mesh.indices {
            let v = self.mesh.vertices[*ind as usize];
            // Nicht jedes Feld einzeln mischen, das ist deutlich schneller und reicht.
            hasher.hash(v.pos.x.to_bits());
            hasher.hash(v.pos.y.to_bits());
            hasher.hash(v.uv.x.to_bits());
            hasher.hash(v.uv.y.to_bits());
            hasher.hash(u32::from_le_bytes(v.color.to_array()));
            hasher.fnv_wrap();
        }
        hasher.hash_wrap(self.mesh.indices.len() as u32);
        hasher.finalize()
    }
}

/// Netz in Pixeln mit BGRA-Farben, alle Dreiecke gegen den Uhrzeigersinn, dazu die Ausdehnung.
fn prepare_px_mesh(pixels_per_point: f32, mesh: &Mesh) -> (Mesh, Vec2, Vec2) {
    let mut px_mesh = mesh.clone();
    let mut mesh_min = Vec2::splat(f32::MAX);
    let mut mesh_max = Vec2::splat(-f32::MAX);

    for v in px_mesh.vertices.iter_mut() {
        v.pos *= pixels_per_point;
        let d = swizzle_rgba_bgra(v.color.to_array());
        v.color = Color32::from_rgba_premultiplied(d[0], d[1], d[2], d[3]);
        mesh_min = mesh_min.min(v.pos.to_vec2());
        mesh_max = mesh_max.max(v.pos.to_vec2());
    }

    for i in (0..px_mesh.indices.len()).step_by(3) {
        let v0 = px_mesh.vertices[px_mesh.indices[i] as usize];
        let v1 = px_mesh.vertices[px_mesh.indices[i + 1] as usize];
        let v2 = px_mesh.vertices[px_mesh.indices[i + 2] as usize];
        if egui_orient2df(&v0.pos, &v1.pos, &v2.pos) < 0.0 {
            px_mesh.indices.swap(i + 1, i + 2);
        }
    }
    (px_mesh, mesh_min, mesh_max)
}

/// Vormultipliziertes BGRA über deckendem Schwarz: die Farbe bleibt, Alpha wird 255.
#[inline(always)]
fn opaque(p: [u8; 4]) -> [u8; 4] {
    [p[0], p[1], p[2], 255]
}

fn update_canvas_tile(
    simd_impl: AvailableImpl,
    sorted_prim_cache: &[&CachedPrimitive],
    canvas: &mut BufferMutRef,
    tile_x: usize,
    tile_y: usize,
) {
    let tile_x_start = tile_x * TILE_SIZE;
    let tile_y_start = tile_y * TILE_SIZE;
    let tile_x_end = (tile_x_start + TILE_SIZE).min(canvas.width);
    let tile_y_end = (tile_y_start + TILE_SIZE).min(canvas.height);

    for y in tile_y_start..tile_y_end {
        canvas.get_mut_span(tile_x_start, tile_x_end, y).fill([0; 4]);
    }

    let tile_n = [tile_x as u16, tile_y as u16];
    for prim in sorted_prim_cache {
        if !prim.occupied_tiles.contains(&tile_n) {
            continue;
        }
        let min_x = prim.min_x.max(tile_x_start);
        let min_y = prim.min_y.max(tile_y_start);
        let max_x = (prim.min_x + prim.width).min(tile_x_end);
        let max_y = (prim.min_y + prim.height).min(tile_y_end);
        if max_x <= min_x || max_y <= min_y {
            continue;
        }
        let prim_x_min = min_x - prim.min_x;
        let prim_x_max = max_x - prim.min_x;

        dispatch_simd_impl!(simd_impl, |simd_impl| {
            for y in min_y..max_y {
                let prim_row_start = (y - prim.min_y) * prim.width;
                let src_row = &prim.buffer[prim_row_start + prim_x_min..prim_row_start + prim_x_max];
                simd_impl.egui_blend_u8_slice(src_row, canvas.get_mut_span(min_x, max_x, y));
            }
        });
    }
}

/// Zusammengesetztes Bild aus den Primitiven, vormultipliziert und durchsichtig, wo nichts liegt.
#[derive(Default)]
struct Canvas {
    data: Vec<[u8; 4]>,
    width: usize,
    height: usize,
}

impl Canvas {
    /// `true`, wenn sich die Größe geändert hat. Der Inhalt ist dann leer.
    fn resize(&mut self, width: usize, height: usize) -> bool {
        if width == self.width && height == self.height {
            return false;
        }
        self.data.clear();
        self.data.resize(width * height, [0; 4]);
        self.width = width;
        self.height = height;
        true
    }
}

/// Ein gerastertes `ClippedPrimitive` mit seiner Lage im Bild.
struct CachedPrimitive {
    buffer: Vec<[u8; 4]>,
    min_x: usize,
    min_y: usize,
    width: usize,
    height: usize,
    z_order: usize,
    texture_id: egui::TextureId,
    seen_this_frame: bool,
    rendered_this_frame: bool,
    occupied_tiles: Vec<[u16; 2]>,
}

impl CachedPrimitive {
    fn new(min_x: usize, min_y: usize, width: usize, height: usize, z_order: usize, texture_id: egui::TextureId) -> Self {
        CachedPrimitive {
            buffer: vec![[0; 4]; width * height],
            min_x,
            min_y,
            width,
            height,
            z_order,
            texture_id,
            seen_this_frame: true,
            rendered_this_frame: true,
            occupied_tiles: Vec::with_capacity(64),
        }
    }

    /// Merkt sich die Kacheln, in denen das Primitiv mindestens ein nicht ganz durchsichtiges Pixel hat.
    fn update_occupied_tiles(&mut self, tiles_wide: usize, tiles_tall: usize) {
        self.occupied_tiles.clear();
        let max_x = self.min_x + self.width;
        let max_y = self.min_y + self.height;
        let first_tile_x = (self.min_x / TILE_SIZE).min(tiles_wide);
        let first_tile_y = (self.min_y / TILE_SIZE).min(tiles_tall);
        let last_tile_x = max_x.div_ceil(TILE_SIZE).min(tiles_wide);
        let last_tile_y = max_y.div_ceil(TILE_SIZE).min(tiles_tall);

        for tile_y in first_tile_y..last_tile_y {
            let px_start_y = (tile_y * TILE_SIZE).max(self.min_y) - self.min_y;
            let px_end_y = ((tile_y + 1) * TILE_SIZE).min(max_y) - self.min_y;
            for tile_x in first_tile_x..last_tile_x {
                let px_start_x = (tile_x * TILE_SIZE).max(self.min_x) - self.min_x;
                let px_end_x = ((tile_x + 1) * TILE_SIZE).min(max_x) - self.min_x;
                let occupied = (px_start_y..px_end_y).any(|y| {
                    self.buffer[y * self.width + px_start_x..y * self.width + px_end_x].iter().any(|p| *p != [0; 4])
                });
                if occupied {
                    self.occupied_tiles.push([tile_x as u16, tile_y as u16]);
                }
            }
        }
    }
}

/// Veränderbarer Ausschnitt eines Bildpuffers, in den die Rasterung schreibt.
pub(crate) struct BufferMutRef<'a> {
    pub data: &'a mut [[u8; 4]],
    pub width: usize,
    pub height: usize,
}

impl BufferMutRef<'_> {
    #[inline(always)]
    pub fn get_mut_span(&mut self, start: usize, end: usize, y: usize) -> &mut [[u8; 4]] {
        let row_start = y * self.width;
        &mut self.data[row_start + start..row_start + end]
    }

    #[inline(always)]
    pub fn get_mut(&mut self, x: usize, y: usize) -> &mut [u8; 4] {
        &mut self.data[x + y * self.width]
    }
}

#[cfg(test)]
mod tests {
    /// Vertauschte Werte (x und y einer Ecke) sind ein anderes Bild, sonst käme das falsche aus dem
    /// Zwischenspeicher.
    #[test]
    fn swapped_values_hash_differently() {
        let of = |v: [u32; 3]| {
            let mut h = super::hash::Hash64::new_fnv();
            v.iter().for_each(|x| h.hash(*x));
            h.fnv_wrap();
            h.finalize()
        };
        assert_ne!(of([1, 2, 3]), of([2, 1, 3]));
        assert_ne!(of([7, 7, 3]), of([9, 9, 3]));
    }

    use egui::epaint::{ClippedPrimitive, ImageDelta, Primitive};
    use egui::{Color32, ColorImage, Context, Mesh, Pos2, RawInput, Rect, TextureId, TextureOptions, TexturesDelta, ViewportId, pos2, vec2};

    use super::{BACKGROUND, Frame, Renderer, to_color_image};

    const RED_BGRA: [u8; 4] = [0, 0, 255, 255];

    fn without_cache() -> Renderer {
        Renderer { cache_enabled: false, ..Renderer::new() }
    }

    fn pixel(frame: &Frame, x: usize, y: usize) -> [u8; 4] {
        frame.pixels[y * frame.width + x]
    }

    fn full_rect(width: usize, height: usize) -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(width as f32, height as f32))
    }

    fn texture_delta(id: TextureId, image: ColorImage) -> TexturesDelta {
        let mut delta = TexturesDelta::default();
        delta.push(id, ImageDelta::full(image, TextureOptions::LINEAR));
        delta
    }

    /// Einfarbiges Rechteck auf der weißen Standard-Textur, wie egui es für Flächen ausgibt.
    fn rect_prim(rect: Rect, color: Color32, clip: Rect) -> ClippedPrimitive {
        let mut mesh = Mesh::default();
        mesh.add_colored_rect(rect, color);
        ClippedPrimitive { clip_rect: clip, primitive: Primitive::Mesh(mesh) }
    }

    fn white_texture() -> TexturesDelta {
        texture_delta(TextureId::default(), ColorImage::new([1, 1], vec![Color32::WHITE]))
    }

    /// Rotes Rechteck 10,10..20,20.
    fn red_rect(clip: Rect) -> Output {
        let prims = vec![rect_prim(Rect::from_min_max(pos2(10.0, 10.0), pos2(20.0, 20.0)), Color32::RED, clip)];
        Output { prims, delta: white_texture(), ppp: 1.0 }
    }

    #[test]
    fn filled_rect_has_exact_pixels() {
        let mut frame = Frame::new(32, 32);
        let out = red_rect(full_rect(32, 32));
        Renderer::new().render(&mut frame, &out.prims, &out.delta, out.ppp);
        assert_eq!(pixel(&frame, 15, 15), RED_BGRA);
        assert_eq!(pixel(&frame, 10, 10), RED_BGRA);
        assert_eq!(pixel(&frame, 19, 19), RED_BGRA);
        assert_eq!(pixel(&frame, 5, 5), BACKGROUND);
        assert_eq!(pixel(&frame, 20, 20), BACKGROUND);
    }

    /// Fenster über mehrere Monitore: Flächen über 8192 Pixel fehlen nicht und behalten ihre Form,
    /// auch wenn sie zugleich hoch sind (Überlauf der Festkommazahlen).
    #[test]
    fn very_large_shapes_are_drawn() {
        for (w, h) in [(11520, 8), (8, 11520), (15360, 4320)] {
            for cached in [true, false] {
                let mut frame = Frame::new(w, h);
                let (wf, hf) = (w as f32, h as f32);
                let mut mesh = Mesh::default();
                // Schräg (kein Rechteck): der Weg über einzelne Dreiecke
                mesh.colored_vertex(pos2(0.0, 0.0), Color32::RED);
                mesh.colored_vertex(pos2(wf, 0.0), Color32::RED);
                mesh.colored_vertex(pos2(wf, hf), Color32::RED);
                mesh.add_triangle(0, 1, 2);
                let tri = ClippedPrimitive { clip_rect: full_rect(w, h), primitive: Primitive::Mesh(mesh) };
                let mut r = if cached { Renderer::new() } else { without_cache() };
                let out = Output { prims: vec![tri], delta: white_texture(), ppp: 1.0 };
                r.render(&mut frame, &out.prims, &out.delta, out.ppp);
                // Beiderseits der Schräge, auf ganzer Länge
                for i in 1..16 {
                    let (x, y) = (w * i / 16, h * i / 16);
                    let (dx, dy) = (w / 8, h / 8);
                    if x + dx < w {
                        assert_eq!(pixel(&frame, x + dx, y), RED_BGRA, "{w}x{h} Dreieck {i}, Cache {cached}");
                    }
                    if x >= dx && y + dy < h {
                        assert_eq!(pixel(&frame, x - dx, y + dy), BACKGROUND, "{w}x{h} frei {i}, Cache {cached}");
                    }
                }
                let rect = rect_prim(full_rect(w, h), Color32::RED, full_rect(w, h));
                r.render(&mut frame, &[rect], &TexturesDelta::default(), 1.0);
                assert_eq!(pixel(&frame, w - 1, h - 1), RED_BGRA, "{w}x{h} Rechteck, Cache {cached}");
                assert_eq!(pixel(&frame, 0, 0), RED_BGRA, "{w}x{h} Rechteck, Cache {cached}");
            }
        }
    }

    #[test]
    fn clip_rect_cuts_off() {
        let mut frame = Frame::new(32, 32);
        let out = red_rect(Rect::from_min_max(pos2(10.0, 10.0), pos2(15.0, 15.0)));
        Renderer::new().render(&mut frame, &out.prims, &out.delta, out.ppp);
        assert_eq!(pixel(&frame, 12, 12), RED_BGRA);
        assert_eq!(pixel(&frame, 17, 17), BACKGROUND);
        assert_eq!(pixel(&frame, 15, 12), BACKGROUND);
        assert_eq!(pixel(&frame, 12, 15), BACKGROUND);
    }

    #[test]
    fn reorder_and_removal_are_redrawn() {
        // Rot und Grün überlappen bei 10..20: erst Grün oben, dann Rot oben, dann nur noch Grün.
        let red = rect_prim(Rect::from_min_max(Pos2::ZERO, pos2(20.0, 20.0)), Color32::RED, Rect::EVERYTHING);
        let green = rect_prim(Rect::from_min_max(pos2(10.0, 10.0), pos2(30.0, 30.0)), Color32::GREEN, Rect::EVERYTHING);
        let green_bgra = [0, 255, 0, 255];
        let mut renderer = Renderer::new();
        let mut frame = Frame::new(32, 32);
        let first = Output { prims: vec![red.clone(), green.clone()], delta: white_texture(), ppp: 1.0 };
        renderer.render(&mut frame, &first.prims, &first.delta, first.ppp);
        assert_eq!(pixel(&frame, 15, 15), green_bgra);

        let none = TexturesDelta::default();
        assert!(renderer.render(&mut frame, &[green.clone(), red], &none, 1.0).is_some());
        assert_eq!(pixel(&frame, 15, 15), RED_BGRA);

        assert!(renderer.render(&mut frame, &[green], &none, 1.0).is_some());
        assert_eq!(pixel(&frame, 15, 15), green_bgra);
        assert_eq!(pixel(&frame, 5, 5), BACKGROUND);
    }

    #[test]
    fn texture_is_sampled() {
        // Eigene Textur (TextureId::User) kommt über TexturesDelta wie eine verwaltete.
        let id = TextureId::User(7);
        let colors = [Color32::RED, Color32::GREEN, Color32::BLUE, Color32::from_rgb(200, 100, 50)];
        let mut mesh = Mesh::with_texture(id);
        mesh.add_rect_with_uv(full_rect(8, 8), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        let out = Output {
            prims: vec![ClippedPrimitive { clip_rect: full_rect(8, 8), primitive: Primitive::Mesh(mesh) }],
            delta: texture_delta(id, ColorImage::new([2, 2], colors.to_vec())),
            ppp: 1.0,
        };

        let mut frame = Frame::new(8, 8);
        Renderer::new().render(&mut frame, &out.prims, &out.delta, out.ppp);
        let bgra = |c: Color32| [c.b(), c.g(), c.r(), 255];
        assert_eq!(pixel(&frame, 0, 0), bgra(colors[0]));
        assert_eq!(pixel(&frame, 7, 0), bgra(colors[1]));
        assert_eq!(pixel(&frame, 0, 7), bgra(colors[2]));
        assert_eq!(pixel(&frame, 7, 7), bgra(colors[3]));
    }

    /// Textur ohne Glättung in Originalgröße (Systemicons): jeder Bildpunkt kommt unverändert an,
    /// auch auf dem Dreiecksweg und an krummen Stellen. Ein Rundungsfehler verschob sonst die Hälfte
    /// über der Diagonale um einen Pixel.
    #[test]
    fn nearest_texture_is_pixel_exact() {
        for n in [16usize, 18, 20, 23, 27] {
            let id = TextureId::User(9);
            let px = |x: usize, y: usize| Color32::from_rgb(x as u8 * 9, y as u8 * 9, 77);
            let img = ColorImage::new([n, n], (0..n * n).map(|i| px(i % n, i / n)).collect());
            let mut delta = TexturesDelta::default();
            delta.push(id, ImageDelta::full(img, TextureOptions::NEAREST));
            let mut mesh = Mesh::with_texture(id);
            let at = pos2(43.0, 211.0);
            mesh.add_rect_with_uv(Rect::from_min_size(at, egui::Vec2::splat(n as f32)), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            let prims = vec![ClippedPrimitive { clip_rect: full_rect(260, 260), primitive: Primitive::Mesh(mesh) }];
            let mut frame = Frame::new(260, 260);
            Renderer::new().render(&mut frame, &prims, &delta, 1.0);
            delta.clear();
            let wrong = (0..n * n).filter(|i| {
                let c = px(i % n, i / n);
                pixel(&frame, 43 + i % n, 211 + i / n) != [c.b(), c.g(), c.r(), 255]
            });
            assert_eq!(wrong.count(), 0, "{n} Pixel");
        }
    }

    /// Um 90 Grad gedrehte Textur auf einem achsenparallelen Viereck (gedrehte Schrift, etwa der
    /// Reiter des eingeklappten Baums): der Schnellweg für Rechtecke darf die Textur nicht ungedreht
    /// zeichnen. Ein zweites Viereck dahinter, sonst prüft der Renderer das erste gar nicht als
    /// Rechteck.
    #[test]
    fn rotated_texture_on_rect_keeps_rotation() {
        use egui::epaint::Vertex;
        let id = TextureId::User(8);
        let colors = [Color32::RED, Color32::GREEN, Color32::BLUE, Color32::from_rgb(200, 100, 50)];
        let mut mesh = Mesh::with_texture(id);
        // Ecken oben links, oben rechts, unten rechts, unten links; Texturecken um 90 Grad versetzt
        let quad = |mesh: &mut Mesh, min: Pos2, max: Pos2| {
            let base = mesh.vertices.len() as u32;
            for (pos, uv) in [
                (pos2(min.x, min.y), pos2(0.0, 1.0)),
                (pos2(max.x, min.y), pos2(0.0, 0.0)),
                (pos2(max.x, max.y), pos2(1.0, 0.0)),
                (pos2(min.x, max.y), pos2(1.0, 1.0)),
            ] {
                mesh.vertices.push(Vertex { pos, uv, color: Color32::WHITE });
            }
            mesh.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        };
        quad(&mut mesh, Pos2::ZERO, pos2(8.0, 8.0));
        quad(&mut mesh, pos2(20.0, 20.0), pos2(22.0, 22.0));
        let out = Output {
            prims: vec![ClippedPrimitive { clip_rect: full_rect(8, 8), primitive: Primitive::Mesh(mesh) }],
            delta: texture_delta(id, ColorImage::new([2, 2], colors.to_vec())),
            ppp: 1.0,
        };

        let mut frame = Frame::new(8, 8);
        Renderer::new().render(&mut frame, &out.prims, &out.delta, out.ppp);
        let bgra = |c: Color32| [c.b(), c.g(), c.r(), 255];
        assert_eq!(pixel(&frame, 0, 0), bgra(colors[2]), "oben links zeigt die Textur unten links");
        assert_eq!(pixel(&frame, 7, 0), bgra(colors[0]), "oben rechts zeigt die Textur oben links");
        assert_eq!(pixel(&frame, 7, 7), bgra(colors[1]), "unten rechts zeigt die Textur oben rechts");
        assert_eq!(pixel(&frame, 0, 7), bgra(colors[3]), "unten links zeigt die Textur unten rechts");
    }

    #[test]
    fn replaced_texture_rerasterizes_cached() {
        // Gleiche Netze, aber die Textur dahinter wird ganz ersetzt (wie ein neuer Schriftatlas):
        // der Cache muss neu rastern und die betroffenen Pixel melden.
        let id = TextureId::User(3);
        let mut mesh = Mesh::with_texture(id);
        mesh.add_rect_with_uv(Rect::from_min_max(pos2(4.0, 4.0), pos2(20.0, 20.0)), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        let prims = vec![ClippedPrimitive { clip_rect: full_rect(32, 32), primitive: Primitive::Mesh(mesh) }];
        let solid = |c: Color32| ColorImage::new([2, 2], vec![c; 4]);
        let bgra = |c: Color32| [c.b(), c.g(), c.r(), 255];

        let mut cached = Renderer::new();
        let mut frame = Frame::new(32, 32);
        // egui 0.38 verlangt, dass jede Texturänderung vor dem Verwerfen geleert wird.
        let mut red = texture_delta(id, solid(Color32::RED));
        cached.render(&mut frame, &prims, &red, 1.0);
        red.clear();
        assert_eq!(pixel(&frame, 10, 10), bgra(Color32::RED));

        let mut green = texture_delta(id, solid(Color32::GREEN));
        let changed = cached.render(&mut frame, &prims, &green, 1.0);
        let mut direct_frame = Frame::new(32, 32);
        without_cache().render(&mut direct_frame, &prims, &green, 1.0);
        green.clear();
        assert_eq!(pixel(&frame, 10, 10), bgra(Color32::GREEN));
        assert!(frame.pixels == direct_frame.pixels, "Bild nach ersetzter Textur weicht ab");
        let changed = changed.expect("Änderung gemeldet");
        assert!(changed.contains(pos2(10.5, 10.5)) && changed.contains(pos2(4.5, 4.5)) && changed.contains(pos2(19.5, 19.5)), "{changed:?}");
    }

    #[test]
    fn ppp_change_same_size_matches_direct() {
        // Gleiche Pixelgröße, anderer Skalierungsfaktor: der Cache darf nichts vom alten Maßstab behalten.
        let size = [400, 300];
        let mut scene = Scene::new();
        let (mut cached, mut direct) = (Renderer::new(), without_cache());
        let mut cached_frame = Frame::new(size[0], size[1]);
        let mut direct_frame = Frame::new(size[0], size[1]);
        for ppp in [1.0, 1.25] {
            for _ in 0..10 {
                let out = scene.run(size, ppp, None);
                cached.render(&mut cached_frame, &out.prims, &out.delta, out.ppp);
                direct.render(&mut direct_frame, &out.prims, &out.delta, out.ppp);
                assert!(cached_frame.pixels == direct_frame.pixels, "Bild weicht ab (ppp {ppp})");
            }
        }
        assert!(cached_frame.pixels.iter().any(|p| *p != BACKGROUND), "nichts gezeichnet");
    }

    /// Kleine Oberfläche mit Fenster, Text, Haken und Knopf. Merkt sich die Lage des Knopfs, um
    /// ihn später mit der Maus zu treffen.
    struct Scene {
        ctx: Context,
        checked: bool,
        button: Rect,
    }

    /// Eine Ausgabe von egui, fertig zum Rastern.
    struct Output {
        prims: Vec<ClippedPrimitive>,
        delta: TexturesDelta,
        ppp: f32,
    }

    impl Drop for Output {
        /// egui 0.38 verlangt, dass jede Texturänderung abgearbeitet und dann geleert wird.
        fn drop(&mut self) {
            self.delta.clear();
        }
    }

    impl Scene {
        fn new() -> Scene {
            Scene { ctx: Context::default(), checked: false, button: Rect::NOTHING }
        }

        /// Ein Durchlauf von egui für ein Bild von `size` Pixeln.
        fn run(&mut self, size: [usize; 2], ppp: f32, pointer: Option<Pos2>) -> Output {
            let mut raw = RawInput { screen_rect: Some(full_rect(size[0], size[1]) / ppp), ..RawInput::default() };
            raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
            if let Some(p) = pointer {
                raw.events.push(egui::Event::PointerMoved(p));
            }
            let (mut checked, mut button) = (self.checked, Rect::NOTHING);
            let out = self.ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.heading("Überschrift");
                    ui.label("Ein Text mit Umlauten: Größe, Äpfel, Öl");
                });
                egui::Window::new("Fenster").default_pos(pos2(40.0, 60.0)).show(ui.ctx(), |ui| {
                    ui.checkbox(&mut checked, "Haken");
                    ui.label("Noch eine Zeile Text");
                    button = ui.button("Knopf").rect;
                });
            });
            self.button = button;
            Output { prims: self.ctx.tessellate(out.shapes, out.pixels_per_point), delta: out.textures_delta, ppp: out.pixels_per_point }
        }
    }

    /// Zeichnet jede Ausgabe mit und ohne Cache, die Bilder müssen gleich sein. Nach ein paar
    /// gleichen Bildern kommen Haken und Hover dazu: das gemeldete Rechteck umfasst jedes geänderte Pixel.
    fn compare_cached_with_direct(ppp: f32) {
        let size = [400, 300];
        let mut scene = Scene::new();
        let (mut cached, mut direct) = (Renderer::new(), without_cache());
        let mut cached_frame = Frame::new(size[0], size[1]);
        let mut direct_frame = Frame::new(size[0], size[1]);

        // Bis egui eingeschwungen ist: das Fenster blendet über einige Bilder ein.
        let mut settled = false;
        for _ in 0..30 {
            let out = scene.run(size, ppp, None);
            let changed = cached.render(&mut cached_frame, &out.prims, &out.delta, out.ppp);
            direct.render(&mut direct_frame, &out.prims, &out.delta, out.ppp);
            assert!(cached_frame.pixels == direct_frame.pixels, "Bild ohne neue Eingabe weicht ab (ppp {ppp})");
            if changed.is_none() {
                settled = true;
                break;
            }
        }
        assert!(settled, "egui kommt nicht zur Ruhe (ppp {ppp})");
        let before = direct_frame.pixels.clone();

        scene.checked = true;
        let hover = scene.button.center();
        let out = scene.run(size, ppp, Some(hover));
        let changed = cached.render(&mut cached_frame, &out.prims, &out.delta, out.ppp).expect("Änderung gemeldet");
        direct.render(&mut direct_frame, &out.prims, &out.delta, out.ppp);
        assert!(cached_frame.pixels == direct_frame.pixels, "Bild nach Änderung weicht ab (ppp {ppp})");

        let mut differing = 0;
        for (i, (a, b)) in before.iter().zip(&direct_frame.pixels).enumerate() {
            if a != b {
                differing += 1;
                let p = pos2((i % size[0]) as f32 + 0.5, (i / size[0]) as f32 + 0.5);
                assert!(changed.contains(p), "geändertes Pixel {p:?} außerhalb von {changed:?} (ppp {ppp})");
            }
        }
        assert!(differing > 0, "Haken und Hover haben nichts geändert (ppp {ppp})");
        assert!(changed.area() < full_rect(size[0], size[1]).area(), "nur ein Teil neu: {changed:?} (ppp {ppp})");
    }

    #[test]
    fn cache_matches_direct() {
        let out = Scene::new().run([400, 300], 1.0, None);
        let mut cached_frame = Frame::new(400, 300);
        let mut direct_frame = Frame::new(400, 300);
        let changed = Renderer::new().render(&mut cached_frame, &out.prims, &out.delta, out.ppp);
        without_cache().render(&mut direct_frame, &out.prims, &out.delta, out.ppp);
        assert_eq!(changed, Some(full_rect(400, 300)));
        assert!(cached_frame.pixels.iter().any(|p| *p != BACKGROUND), "nichts gezeichnet");
        assert!(cached_frame.pixels == direct_frame.pixels);
    }

    #[test]
    fn cache_matches_direct_after_change() {
        compare_cached_with_direct(1.0);
    }

    #[test]
    fn cache_matches_direct_at_fractional_scale() {
        compare_cached_with_direct(1.25);
        compare_cached_with_direct(1.5);
    }

    #[test]
    fn resize_redraws_everything() {
        let mut scene = Scene::new();
        let (mut cached, mut direct) = (Renderer::new(), without_cache());
        let mut frame = Frame::new(400, 300);
        let mut direct_frame = Frame::new(400, 300);
        let out = scene.run([400, 300], 1.0, None);
        cached.render(&mut frame, &out.prims, &out.delta, out.ppp);
        direct.render(&mut direct_frame, &out.prims, &out.delta, out.ppp);

        frame.resize(500, 350);
        direct_frame.resize(500, 350);
        let out = scene.run([500, 350], 1.0, None);
        let changed = cached.render(&mut frame, &out.prims, &out.delta, out.ppp);
        direct.render(&mut direct_frame, &out.prims, &out.delta, out.ppp);
        assert_eq!(changed, Some(full_rect(500, 350)));
        assert!(frame.pixels == direct_frame.pixels);
    }

    #[test]
    fn frame_back_to_old_size_is_redrawn() {
        // Gleiche Oberfläche, aber der Frame war zwischendurch 0x0 oder ist neu: alles muss wieder hinein.
        for variant in ["0x0 mit render", "0x0 ohne render", "neuer Frame"] {
            let mut scene = Scene::new();
            let (mut cached, mut direct) = (Renderer::new(), without_cache());
            let mut frame = Frame::new(400, 300);
            let mut direct_frame = Frame::new(400, 300);
            let mut settled = None;
            for _ in 0..30 {
                let out = scene.run([400, 300], 1.0, None);
                direct.render(&mut direct_frame, &out.prims, &out.delta, out.ppp);
                if cached.render(&mut frame, &out.prims, &out.delta, out.ppp).is_none() {
                    settled = Some(out);
                    break;
                }
            }
            let out = settled.expect("egui kommt nicht zur Ruhe");
            let none = TexturesDelta::default();

            match variant {
                "0x0 mit render" => {
                    frame.resize(0, 0);
                    assert_eq!(cached.render(&mut frame, &out.prims, &none, out.ppp), None);
                    frame.resize(400, 300);
                }
                "0x0 ohne render" => {
                    frame.resize(0, 0);
                    frame.resize(400, 300);
                }
                _ => frame = Frame::new(400, 300),
            }
            let changed = cached.render(&mut frame, &out.prims, &none, out.ppp);
            assert_eq!(changed, Some(full_rect(400, 300)), "{variant}");
            assert!(frame.pixels == direct_frame.pixels, "{variant}: Bild weicht ab");
            assert_eq!(cached.render(&mut frame, &out.prims, &none, out.ppp), None, "{variant}: danach wieder nur Geändertes");
        }
    }

    #[test]
    fn unchanged_frame_reports_none() {
        let mut scene = Scene::new();
        let mut renderer = Renderer::new();
        let mut frame = Frame::new(400, 300);
        let out = scene.run([400, 300], 1.0, None);
        assert!(renderer.render(&mut frame, &out.prims, &out.delta, out.ppp).is_some());
        let before = frame.pixels.clone();
        assert_eq!(renderer.render(&mut frame, &out.prims, &TexturesDelta::default(), out.ppp), None);
        assert!(frame.pixels == before);
    }

    /// Oberfläche wie in einem der Programme: Menü, Werkzeugleiste, Gruppenbaum, Eintragsliste mit 40 Zeilen und
    /// 5 Spalten, Detailbereich mit OTP-Restzeit, Statusleiste.
    struct ListWindow {
        ctx: Context,
    }

    impl ListWindow {
        /// `secs` (Restzeit des OTP-Codes) ändert sich jede Sekunde, alles andere bleibt.
        fn run(&mut self, size: [usize; 2], ppp: f32, secs: usize) -> Output {
            let mut raw = RawInput { screen_rect: Some(full_rect(size[0], size[1]) / ppp), ..RawInput::default() };
            raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
            let out = self.ctx.run_ui(raw, |ui| {
                egui::Panel::top("menu").show(ui, |ui| {
                    egui::MenuBar::new().ui(ui, |ui| {
                        for name in ["Datei", "Gruppe", "Eintrag", "Suchen", "Ansicht", "Extras", "Team", "Hilfe"] {
                            ui.menu_button(name, |ui| ui.label("Eintrag"));
                        }
                    });
                });
                egui::Panel::top("werkzeuge").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for i in 0..14 {
                            let _ = ui.button(format!("W{i}"));
                        }
                    });
                });
                egui::Panel::bottom("status").exact_size(24.0).show(ui, |ui| {
                    ui.label("1 von 40 ausgewählt");
                });
                egui::Panel::bottom("details").exact_size(118.0).show(ui, |ui| {
                    ui.label("Gruppe: Beispiel-Datenbank. Titel: Eintrag 1. Benutzername: admin. Passwort: ********.");
                    ui.label(format!("OTP: 123 456 (noch {secs} s). URL: https://example.com/"));
                    ui.label("Passwort nach Wartung erneuert");
                });
                egui::Panel::left("gruppen").exact_size(298.0).show(ui, |ui| {
                    for i in 0..15 {
                        ui.label(format!("Gruppe {i}"));
                    }
                });
                egui::CentralPanel::default().show(ui, |ui| {
                    egui::Grid::new("liste").striped(true).show(ui, |ui| {
                        for row in 0..40 {
                            ui.label(format!("Eintrag {row} mit langem Titel"));
                            ui.label(format!("benutzer{row}@example.com"));
                            ui.label("********");
                            ui.label(format!("https://portal{row}.example.com/login"));
                            ui.label("Kommentar zum Eintrag");
                            ui.end_row();
                        }
                    });
                });
            });
            Output { prims: self.ctx.tessellate(out.shapes, out.pixels_per_point), delta: out.textures_delta, ppp: out.pixels_per_point }
        }
    }

    /// Misst das Zeichnen im maximierten Fenster, nur im Speicher: volles Neuzeichnen und ein
    /// Bild, in dem nur die OTP-Restzeit weiterzählt. Aufruf:
    /// `cargo test --release measure_render -- --ignored --nocapture`
    #[test]
    #[ignore = "Messung, von Hand starten"]
    fn measure_render() {
        const RUNS: u32 = 20;
        for (size, ppp) in [([1920, 1080], 1.0), ([2560, 1440], 1.5)] {
            let mut ui = ListWindow { ctx: Context::default() };

            // Einschwingen, bis egui keine Texturen mehr nachschiebt; die Ausgaben behalten die Texturen.
            let mut warmup = Vec::new();
            for _ in 0..10 {
                warmup.push(ui.run(size, ppp, 30));
            }
            let steps: Vec<Output> = (0..=RUNS as usize).map(|i| ui.run(size, ppp, 30 - i % 30)).collect();
            assert!(steps.iter().all(|s| s.delta.is_empty()), "egui schiebt noch Texturen nach");
            let none = TexturesDelta::default();

            // Volles Neuzeichnen: frischer Renderer mit allen Texturen, erstes Bild in voller Größe.
            let mut full = std::time::Duration::ZERO;
            for _ in 0..RUNS {
                let mut renderer = Renderer::new();
                let mut tiny = Frame::new(1, 1);
                for out in &warmup {
                    renderer.render(&mut tiny, &[], &out.delta, out.ppp);
                }
                let mut frame = Frame::new(size[0], size[1]);
                let start = std::time::Instant::now();
                let changed = renderer.render(&mut frame, &steps[0].prims, &none, ppp);
                full += start.elapsed();
                assert_eq!(changed, Some(full_rect(size[0], size[1])));
            }

            // Laufende Restzeit: je Bild ändert sich nur eine Zahl im Detailbereich.
            let mut renderer = Renderer::new();
            let mut frame = Frame::new(size[0], size[1]);
            for out in &warmup {
                renderer.render(&mut frame, &out.prims, &out.delta, out.ppp);
            }
            renderer.render(&mut frame, &steps[0].prims, &none, ppp);
            let (mut tick, mut area) = (std::time::Duration::ZERO, 0.0);
            for step in &steps[1..] {
                let start = std::time::Instant::now();
                let changed = renderer.render(&mut frame, &step.prims, &none, ppp).expect("Restzeit ändert das Bild");
                tick += start.elapsed();
                area += changed.area();
            }

            println!(
                "{} x {} bei ppp {ppp}: {} Primitive, volles Neuzeichnen {:.2} ms, Bild mit neuer Restzeit {:.2} ms ({:.1} % der Fläche neu), Mittel über {RUNS} Läufe",
                size[0],
                size[1],
                steps[0].prims.len(),
                full.as_secs_f64() * 1000.0 / RUNS as f64,
                tick.as_secs_f64() * 1000.0 / RUNS as f64,
                area as f64 * 100.0 / RUNS as f64 / (size[0] * size[1]) as f64,
            );
        }
    }

    #[test]
    fn to_color_image_swaps_channels() {
        let mut frame = Frame::new(1, 1);
        frame.pixels[0] = [1, 2, 3, 255];
        let image = to_color_image(&frame);
        assert_eq!(image.resolution(), [1, 1]);
        assert_eq!(image.pixels()[0], Color32::from_rgba_premultiplied(3, 2, 1, 255));
    }

    #[test]
    fn keep_alpha_leaves_empty_pixels_transparent() {
        let mut frame = Frame::new(64, 64);
        let mut delta = white_texture();
        Renderer::with_alpha().render(&mut frame, &[], &delta, 1.0);
        delta.clear();
        assert!(frame.pixels.iter().all(|p| *p == [0, 0, 0, 0]));
    }

    #[test]
    fn keep_alpha_writes_premultiplied() {
        let mut frame = Frame::new(64, 64);
        let prims = vec![rect_prim(full_rect(64, 64), Color32::from_black_alpha(128), full_rect(64, 64))];
        let mut delta = white_texture();
        Renderer::with_alpha().render(&mut frame, &prims, &delta, 1.0);
        delta.clear();
        assert!(frame.pixels.iter().all(|p| *p == [0, 0, 0, 128]), "{:?}", frame.pixels[0]);
    }

    #[test]
    fn opaque_mode_sets_alpha_255() {
        let mut frame = Frame::new(64, 64);
        let prims = vec![rect_prim(full_rect(64, 64), Color32::from_black_alpha(128), full_rect(64, 64))];
        let mut delta = white_texture();
        Renderer::new().render(&mut frame, &prims, &delta, 1.0);
        delta.clear();
        assert!(frame.pixels.iter().all(|p| p[3] == 255));
    }

    #[test]
    fn to_color_image_keeps_premultiplied_alpha() {
        let mut frame = Frame::new(1, 1);
        frame.pixels[0] = [10, 20, 30, 128];
        let image = to_color_image(&frame);
        assert_eq!(image.pixels()[0], Color32::from_rgba_premultiplied(30, 20, 10, 128));
    }

    #[test]
    fn shared_textures_draw_in_new_renderer() {
        let mut first = Renderer::with_alpha();
        let mut frame = Frame::new(32, 32);
        let mut delta = white_texture();
        first.render(&mut frame, &[], &delta, 1.0);
        delta.clear();
        let mut second = Renderer::new().sharing_textures(&first);
        let mut other = Frame::new(32, 32);
        let out = red_rect(full_rect(32, 32));
        second.render(&mut other, &out.prims, &TexturesDelta::default(), 1.0);
        assert_eq!(pixel(&other, 15, 15), RED_BGRA, "Textur aus dem ersten Renderer ist bekannt");
    }

    #[test]
    fn applied_textures_reach_renderer_without_drawing() {
        let mut renderer = Renderer::new();
        let mut delta = white_texture();
        renderer.apply_textures(&delta);
        delta.clear();
        let mut frame = Frame::new(32, 32);
        let out = red_rect(full_rect(32, 32));
        renderer.render(&mut frame, &out.prims, &TexturesDelta::default(), 1.0);
        assert_eq!(pixel(&frame, 15, 15), RED_BGRA);
    }

    /// Die unsichtbare Trefferfläche hat Alpha 1; der Renderer darf das nicht auf 0 runden,
    /// sonst fallen Klicks und gezogene Dateien durch die Lücken.
    #[test]
    fn keep_alpha_keeps_alpha_one() {
        let mut frame = Frame::new(64, 64);
        let prims = vec![rect_prim(full_rect(64, 64), Color32::from_black_alpha(1), full_rect(64, 64))];
        let mut delta = white_texture();
        Renderer::with_alpha().render(&mut frame, &prims, &delta, 1.0);
        delta.clear();
        assert!(frame.pixels.iter().all(|p| p[3] >= 1), "{:?}", frame.pixels[0]);
    }
}
