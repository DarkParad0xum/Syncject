fn main() {
    println!("cargo:rerun-if-changed=assets/syncject.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/syncject.ico").set("ProductName", "Syncject").set("FileDescription", "Syncject");
        res.compile().expect("Programmsymbol");
    }
}
