mod app;
mod engine;
mod game;
mod importers;
mod openings;
mod review;
mod settings;
mod sound;
mod update;

slint::include_modules!();

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(|a| a == "--dump-sounds").unwrap_or(false) {
        sound::dump(args.get(1).map(|s| s.as_str()).unwrap_or("/tmp/kibitz-sounds"));
        return;
    }
    if args.first().map(|a| a == "--review").unwrap_or(false) {
        eprintln!("The CLI review harness was removed; open the file in the app instead.");
        return;
    }
    app::run(args.into_iter().find(|a| !a.starts_with('-')));
}
