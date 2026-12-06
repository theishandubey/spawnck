fn main() {
    let code = spawnck::cli::main();
    spawnck::peak::report();
    std::process::exit(code);
}
