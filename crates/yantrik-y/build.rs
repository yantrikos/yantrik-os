fn main() {
    // The shared theme (colours, the interface face, bundled: nothing is read from the person's
    // folder) and the brand mark the seed draws.
    yantrik_app_build::UiBuild::new().compile("ui/y.slint");
    println!("cargo:rerun-if-changed=../../brand/yantrik-mark.svg");
    println!("cargo:rerun-if-changed=../../packaging/labwc/yantrik-window-locator-unstable-v1.xml");
}
