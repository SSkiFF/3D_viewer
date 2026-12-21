#![windows_subsystem = "windows"]

fn main() -> anyhow::Result<()> {
    viewer_3d::runner::run_desktop()
}
