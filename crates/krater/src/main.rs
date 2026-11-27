use krater_engine::config::RenderResolution;

fn main() {
    let r = RenderResolution::default();
    println!("krater {} (intern {}x{})", env!("CARGO_PKG_VERSION"), r.width, r.height);
}
