//! Entry point of the `porter` binary: hands the arguments to `cli::run`.

fn main() -> std::process::ExitCode {
    let mut out = std::io::stdout().lock();
    let mut err = std::io::stderr().lock();
    porter::cli::run(std::env::args_os().skip(1), &mut out, &mut err).into()
}
