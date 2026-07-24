pub fn section(title: &str) {
    println!("\n== {title} ==");
}

pub fn row(label: &str, value: impl std::fmt::Display) {
    println!("  {label:<24} {value}");
}

pub fn item(value: impl std::fmt::Display) {
    println!("  - {value}");
}
