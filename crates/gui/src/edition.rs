//! Places where a build of the program can add its own menu items and messages. This one adds nothing.

use egui::Ui;

use crate::app::App;

/// Further texts for error keys: key, German, English.
pub const TEXTS: &[(&str, &str, &str)] = &[];

/// In the menu "File".
pub fn file_menu(_: &mut App, _: &mut Ui, _open: bool) {}

/// On the empty page "Jobs".
pub fn no_jobs(_: &mut App, _: &mut Ui) {}

/// License of the program itself, shown before those of the packages.
pub const LICENSE: &str = "# Syncject and Frameject\n\nMIT License\n\nCopyright (c) 2026 DarkParad0xum\n\nPermission is hereby granted, free of charge, to any person obtaining a copy\nof this software and associated documentation files (the \"Software\"), to deal\nin the Software without restriction, including without limitation the rights\nto use, copy, modify, merge, publish, distribute, sublicense, and/or sell\ncopies of the Software, and to permit persons to whom the Software is\nfurnished to do so, subject to the following conditions:\n\nThe above copyright notice and this permission notice shall be included in all\ncopies or substantial portions of the Software.\n\nTHE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR\nIMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,\nFITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE\nAUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER\nLIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,\nOUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE\nSOFTWARE.\n\n";
