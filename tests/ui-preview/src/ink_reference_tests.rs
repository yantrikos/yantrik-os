//! The `ink-reference` scene: YInk (solid, dotted, held), YReceiptRow in each state and the Ember
//! diamond, drawn by the production kit on the ground the desktop uses. One PNG at the size given.
use super::*;

pub fn run(w: &MinimalSoftwareWindow, output: &str, width: u32, height: u32) -> Result<(), Box<dyn std::error::Error>> {
    let ui = InkReference::new()?;
    ui.show()?;
    w.set_size(slint::PhysicalSize::new(width, height));
    let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(width, height);
    for _ in 0..3 {
        slint::platform::update_timers_and_animations();
        w.request_redraw();
        w.draw_if_needed(|r| { r.render(pixels.make_mut_slice(), width as usize); });
    }
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(output)?), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(pixels.as_bytes())?;
    println!("Rendered {output} ({width}x{height})");
    Ok(())
}
