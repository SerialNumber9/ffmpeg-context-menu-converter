//! ffctx — a small, dependency-free CLI that drives the system ffmpeg.

mod cli;
mod engine;
mod formats;
mod json;
mod paths;
mod probe;
mod quality;
mod tools;

use cli::Command;
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match cli::parse(&args) {
        Ok(command) => {
            if let Err(error) = run(command) {
                eprintln!("ffctx: {error}");
                std::process::exit(1);
            }
        }
        Err(error) => {
            if let Some(help) = error.strip_prefix("__HELP__") {
                println!("{help}");
            } else {
                eprintln!("ffctx: {error}");
                std::process::exit(2);
            }
        }
    }
}

fn run(command: Command) -> Result<(), String> {
    match command {
        // Extension point: registry install/uninstall commands will be added
        // here by the shell-integration worker.
        Command::Probe { file, verbose } => {
            let info = probe::probe(Path::new(&file), verbose)?;
            println!("{}", info.to_json().to_json_string());
            Ok(())
        }
        Command::Convert {
            input,
            output_format,
            quality,
            output,
            gpu,
            overwrite,
            verbose,
        } => {
            let options = engine::ConvertOptions {
                input: Path::new(&input),
                output_format: &output_format,
                quality,
                output: output.as_deref(),
                gpu,
                overwrite,
                verbose,
            };
            let result = engine::convert(&options)?;
            println!("{}", result.display());
            Ok(())
        }
        Command::SelfTest { verbose } => {
            println!("ffctx {}", env!("CARGO_PKG_VERSION"));
            let mut ok = true;
            for tool in ["ffmpeg", "ffprobe"] {
                match tools::find_tool(tool) {
                    Some(path) => println!("{tool}: {}", path.display()),
                    None => {
                        println!("{tool}: MISSING");
                        ok = false;
                    }
                }
            }
            if let Some(ffmpeg) = tools::find_tool("ffmpeg") {
                match tools::detect_gpu_encoder(&ffmpeg, verbose) {
                    Some(encoder) => println!("gpu: available ({})", encoder.name()),
                    None => println!("gpu: unavailable (CPU fallback will be used)"),
                }
            }
            if !ok {
                return Err("self-test failed: ffmpeg/ffprobe not found".to_string());
            }
            Ok(())
        }
    }
}
