fn main() {
    if cfg!(target_os = "windows") {
        let mut res = winres::WindowsResource::new();
        res.set_icon("icon.ico");
        res.set("FileVersion", "0.1.9");
        res.set("ProductName", "3D Point Cloud Viewer by АртЁм!");
        res.set("FileDescription", "3D Point Cloud Viewer by АртЁм!");
        res.set("LegalCopyright", "Copyright (C) 2026");
        res.compile().unwrap();
    }
}