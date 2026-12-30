fn main() {
    println!("cargo:rerun-if-changed=../../ui");
    println!("cargo:rerun-if-changed=assets/margin.ico");
    let mut resource = winresource::WindowsResource::new();
    resource.set_icon("assets/margin.ico").set("FileDescription", "Margin").set("ProductName", "Margin");
    resource.compile().expect("embedding the icon");
}
