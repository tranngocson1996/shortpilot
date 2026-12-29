//! Vẽ icon app 1024×1024: cargo run --example make_icon -- icon.png
fn main() -> anyhow::Result<()> {
    let out = std::env::args().nth(1).unwrap_or_else(|| "icon.png".into());
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
<defs>
<linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#8b5cf6"/><stop offset="1" stop-color="#4338ca"/></linearGradient>
</defs>
<rect x="64" y="64" width="896" height="896" rx="200" fill="url(#g)"/>
<rect x="330" y="200" width="364" height="624" rx="64" fill="none" stroke="#ffffff" stroke-opacity="0.9" stroke-width="36"/>
<path d="M455 400 L455 624 L635 512 Z" fill="#ffffff"/>
<circle cx="760" cy="250" r="44" fill="#facc15"/>
</svg>"##;
    shortpilot::scene::render_png(svg, 1024, 1024, std::path::Path::new(&out))?;
    Ok(())
}
