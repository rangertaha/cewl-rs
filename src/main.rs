use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU8, Ordering};

use anyhow::{Context, Result, bail};
use clap::CommandFactory;

use cewl_rs::cli::Args;
use cewl_rs::{crawl, output};

/// Exit status for the first SIGINT (130) or SIGTERM (143), 0 if none came.
static SIGNALLED: AtomicU8 = AtomicU8::new(0);

#[tokio::main]
async fn main() -> ExitCode {
    let status = match run().await {
        Ok(()) => ExitCode::SUCCESS,
        // The reader went away (e.g. piped into `head`); that's not an error.
        Err(e) if is_broken_pipe(&e) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e:?}");
            return ExitCode::FAILURE;
        }
    };
    match SIGNALLED.load(Ordering::SeqCst) {
        0 => status,
        code => ExitCode::from(code),
    }
}

/// Watches for SIGINT and SIGTERM. The first one completes the returned
/// future, so the crawl stops and what it found is still written; a second
/// one exits at once. Signals that were ignored when the program started
/// (e.g. SIGINT for `cewl-rs ... &` in a script) stay ignored.
fn watch_signals() -> impl Future<Output = ()> {
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let listen = |kind: SignalKind, num: libc::c_int| {
            (!was_ignored(num)).then(|| signal(kind).ok()).flatten()
        };
        let int = listen(SignalKind::interrupt(), libc::SIGINT);
        let term = listen(SignalKind::terminate(), libc::SIGTERM);
        if int.is_some() || term.is_some() {
            tokio::spawn(async move {
                let (mut int, mut term) = (int, term);
                let mut tx = Some(tx);
                loop {
                    let code = tokio::select! {
                        Some(()) = recv(&mut int) => 130,
                        Some(()) = recv(&mut term) => 143,
                        else => return,
                    };
                    match tx.take() {
                        Some(tx) => {
                            SIGNALLED.store(code, Ordering::SeqCst);
                            let _ = tx.send(());
                        }
                        None => std::process::exit(code.into()),
                    }
                }
            });
        }
    }
    #[cfg(not(unix))]
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            SIGNALLED.store(130, Ordering::SeqCst);
            let _ = tx.send(());
            if tokio::signal::ctrl_c().await.is_ok() {
                std::process::exit(130);
            }
        }
    });
    async {
        // No watcher (the sender was dropped) means no stop.
        if rx.await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

#[cfg(unix)]
async fn recv(sig: &mut Option<tokio::signal::unix::Signal>) -> Option<()> {
    match sig {
        Some(s) => s.recv().await,
        None => std::future::pending().await,
    }
}

/// Whether `signum` was set to be ignored when the program started.
#[cfg(unix)]
fn was_ignored(signum: libc::c_int) -> bool {
    // SAFETY: a null new action only reads the current one into `old`.
    unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        libc::sigaction(signum, std::ptr::null(), &mut old) == 0
            && old.sa_sigaction == libc::SIG_IGN
    }
}

fn is_broken_pipe(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        c.downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe)
    })
}

async fn run() -> Result<()> {
    let args = Args::parse_checked();
    if let Some(shell) = args.completions {
        clap_complete::generate(shell, &mut Args::command(), "cewl-rs", &mut io::stdout());
        return Ok(());
    }
    if args.man {
        clap_mangen::Man::new(Args::command()).render(&mut io::stdout())?;
        return Ok(());
    }

    let cfg = args.to_config()?;
    // Opened before crawling, so a bad path fails at once rather than after
    // the whole crawl.
    let words_file = args.output.as_deref().map(OutFile::open).transpose()?;
    let email_file = args.email_file.as_deref().map(OutFile::open).transpose()?;
    let meta_file = args.meta_file.as_deref().map(OutFile::open).transpose()?;
    let stop = watch_signals();
    let mut result = crawl::crawl_until(&cfg, stop).await?;
    let fetched = !result.pages.is_empty() || result.documents > 0;
    if result.interrupted {
        if !fetched {
            // Nothing to write; any existing -w file is left alone.
            eprintln!("interrupted before any page was fetched");
            return Ok(());
        }
        eprintln!(
            "interrupted, writing the words from the {} pages fetched so far",
            result.pages.len()
        );
    } else if !fetched {
        bail!(
            "no pages could be fetched from {}",
            crawl::Shown(&cfg.start)
        );
    }

    if cfg.verbose {
        cfg.progress(format_args!(
            "{} pages, {} unique words, {} emails",
            result.pages.len(),
            result.words.len(),
            result.emails.len()
        ));
        if cfg.groups > 0 {
            cfg.progress(format_args!("{} unique word groups", result.groups.len()));
        }
        if cfg.meta {
            cfg.progress(format_args!(
                "{} documents, {} names in their metadata",
                result.documents,
                result.meta.len()
            ));
        }
    }

    // -n: the -w file is still emptied, and JSON gets empty word and group
    // lists. As in CeWL, -n leaves out the -g groups too.
    if args.no_words {
        result.words.clear();
        result.groups.clear();
    }

    let mut out: Box<dyn Write> = match words_file {
        Some(f) => Box::new(BufWriter::new(f.replace()?)),
        None => Box::new(BufWriter::new(io::stdout().lock())),
    };

    // --email-file implies -e; the emails then go only to that file.
    let emails = args.email || args.email_file.is_some();
    if args.json {
        output::write_json(
            &mut out,
            &result,
            args.groups.is_some(),
            emails && args.email_file.is_none(),
            cfg.meta && args.meta_file.is_none(),
        )?;
    } else {
        output::write_words(&mut out, &result, args.count)?;
    }
    out.flush()?;
    drop(out);

    // The emails, then the metadata (-a), each to its own file, or after
    // the words on stdout as CeWL lists them.
    // A header separates a list from what was printed before it on stdout:
    // the -v progress or the words. With -n or -w and no -v, the first list
    // on stdout has nothing before it.
    let before = !args.json && (cfg.verbose || (args.output.is_none() && !args.no_words));
    let emails_on_stdout = !args.json && emails && args.email_file.is_none();
    if emails {
        write_list(
            email_file,
            args.json,
            before,
            "Email addresses found:",
            |mut w| output::write_emails(&mut w, &result),
        )?;
    }
    if cfg.meta {
        let header = before || emails_on_stdout;
        write_list(meta_file, args.json, header, "Meta data found:", |mut w| {
            output::write_meta(&mut w, &result)
        })?;
    }
    Ok(())
}

/// Writes a list to its own file if one was given, else to stdout after a
/// header line. With --json it's already in the JSON.
fn write_list(
    file: Option<OutFile>,
    json: bool,
    header: bool,
    title: &str,
    write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Result<()> {
    match file {
        Some(f) => {
            let mut f = BufWriter::new(f.replace()?);
            write(&mut f)?;
            f.flush()?;
        }
        None if json => {}
        None => {
            let mut stdout = io::stdout().lock();
            if header {
                writeln!(stdout, "\n{title}")?;
            }
            write(&mut stdout)?;
        }
    }
    Ok(())
}

/// An output file opened before the crawl. Its old contents stay until
/// [`OutFile::replace`]; if it didn't exist and is never written (no pages,
/// an error), it's removed again.
struct OutFile {
    file: Option<File>,
    path: PathBuf,
    created: bool,
}

impl OutFile {
    fn open(path: &Path) -> Result<Self> {
        let err = || format!("can't create {}", path.display());
        let (file, created) = match OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(f) => (f, true),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (
                OpenOptions::new()
                    .write(true)
                    .open(path)
                    .with_context(err)?,
                false,
            ),
            Err(e) => return Err(e).with_context(err),
        };
        Ok(Self {
            file: Some(file),
            path: path.to_path_buf(),
            created,
        })
    }

    /// Empties the file (if it's a regular one, not e.g. /dev/stdout) for
    /// writing.
    fn replace(mut self) -> Result<File> {
        let file = self.file.take().expect("file is only taken here");
        if file.metadata()?.is_file() {
            file.set_len(0)
                .with_context(|| format!("can't write {}", self.path.display()))?;
        }
        Ok(file)
    }
}

impl Drop for OutFile {
    fn drop(&mut self) {
        if self.created && self.file.is_some() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}
