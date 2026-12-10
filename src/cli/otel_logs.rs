use super::RunOutcome;
use crate::Store;
use std::io::Write as _;
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub struct OtlpImportArgs {
    /// Binary OTLP ExportLogsServiceRequest to import.
    pub input: PathBuf,

    /// Local database path. Defaults to the standard BotSpy store.
    #[arg(long)]
    pub db: Option<PathBuf>,
}

#[derive(Debug, clap::Args)]
pub struct OtlpExportArgs {
    /// Destination for the binary OTLP logs request. Must be a new file.
    pub output: PathBuf,

    /// Export only the canonical history for this exact session ID.
    #[arg(long)]
    pub session: Option<String>,

    /// Local database path. Defaults to the standard BotSpy store.
    #[arg(long)]
    pub db: Option<PathBuf>,
}

fn open(db: Option<PathBuf>) -> Result<Store, RunOutcome> {
    match db {
        Some(path) => Store::open(path),
        None => Store::open_default(),
    }
    .map_err(|err| RunOutcome::fail(3, format!("{err}\n")))
}

pub fn import(args: OtlpImportArgs) -> RunOutcome {
    let bytes = match std::fs::read(&args.input) {
        Ok(bytes) => bytes,
        Err(err) => return RunOutcome::fail(3, format!("read OTLP request: {err}\n")),
    };
    let store = match open(args.db) {
        Ok(store) => store,
        Err(outcome) => return outcome,
    };
    match store.import_otlp_logs(&bytes) {
        Ok(report) => RunOutcome::ok(format!(
            "{}: {} log records, {} matching Claude Code tool results\n",
            if report.added {
                "Imported"
            } else {
                "Already imported"
            },
            report.records,
            report.matched_tool_results,
        )),
        Err(err) => RunOutcome::fail(3, format!("{err}\n")),
    }
}

pub fn export(args: OtlpExportArgs) -> RunOutcome {
    let store = match open(args.db) {
        Ok(store) => store,
        Err(outcome) => return outcome,
    };
    let data = match args.session {
        Some(id) => store.export_history(&id),
        None => store.export_otlp_logs(),
    };
    let data = match data {
        Ok(data) => data,
        Err(crate::StoreError::UnknownSession { id }) => {
            return RunOutcome::fail(1, format!("unknown session {id}\n"));
        }
        Err(err) => return RunOutcome::fail(3, format!("{err}\n")),
    };
    let parent = args.output.parent().filter(|p| !p.as_os_str().is_empty());
    let parent = parent.unwrap_or_else(|| std::path::Path::new("."));
    let result = (|| -> std::io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(&data)?;
        file.persist_noclobber(&args.output)?;
        Ok(())
    })();
    match result {
        Ok(()) => RunOutcome::ok(format!("Exported {} bytes of OTLP logs\n", data.len())),
        Err(err) => RunOutcome::fail(3, format!("write OTLP request: {err}\n")),
    }
}
