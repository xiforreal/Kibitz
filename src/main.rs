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

fn install_crash_log() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(d) = dirs::cache_dir() {
            let dir = d.join("kibitz");
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join("crash.log"), format!("{info}\n{}", std::backtrace::Backtrace::force_capture()));
        }
        prev(info);
    }));
}

fn main() {
    install_crash_log();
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
