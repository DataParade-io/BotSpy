use std::path::PathBuf;
use std::process::Command;

use super::RunOutcome;

#[derive(Debug, clap::Args)]
pub struct LoginArgs {
    /// Public sign-in configuration provided by your BotSpy administrator.
    #[arg(long)]
    pub config: PathBuf,
}

#[derive(Debug, clap::Args)]
pub struct UploadArgs {
    /// Binary OTLP logs file produced by botspy otlp-export.
    pub file: PathBuf,

    /// Public sign-in configuration for the same account used to log in.
    #[arg(long)]
    pub config: PathBuf,

    /// Stable label for this machine within your BotSpy account.
    #[arg(long)]
    pub machine: String,
}

pub fn login(args: LoginArgs, action: &str) -> RunOutcome {
    let mut command = helper(action);
    command.arg("--config").arg(args.config);
    run(command)
}

pub fn upload(args: UploadArgs) -> RunOutcome {
    let mut command = helper("upload");
    command
        .arg(args.file)
        .arg("--config")
        .arg(args.config)
        .arg("--machine")
        .arg(args.machine);
    run(command)
}

fn helper(action: &str) -> Command {
    let python = std::env::var_os("BOTSPY_CLOUD_PYTHON")
        .unwrap_or_else(|| if cfg!(windows) { "python" } else { "python3" }.into());
    let mut command = Command::new(python);
    command.args(["-I", "-c", include_str!("cloud_login.py"), action]);
    command
}

fn run(mut command: Command) -> RunOutcome {
    // Inherit the terminal so browser instructions are visible before sign-in completes.
    match command.status() {
        Ok(status) => RunOutcome {
            code: status.code().unwrap_or(3),
            stdout: String::new(),
            stderr: String::new(),
        },
        Err(err) => RunOutcome::fail(
            3,
            format!("Could not start BotSpy cloud login helper: {err}. Set BOTSPY_CLOUD_PYTHON to the Python interpreter with BotSpy's login dependencies.\n"),
        ),
    }
}
