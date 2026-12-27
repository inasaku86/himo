fn main() {
    if let Err(err) = himo::run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}
