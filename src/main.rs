use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{CommandFactory, Parser};

use cewl_rs::cli::Args;
use cewl_rs::{crawl, output};

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        // The reader went away (e.g. piped into `head`); that's not an error.
        Err(e) if is_broken_pipe(&e) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e:?}");
            ExitCode::FAILURE
        }
    }
}

fn is_broken_pipe(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        c.downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe)
    })
}

async fn run() -> Result<()> {
    let args = Args::parse();
    if let Some(shell) = args.completions {
        clap_complete::generate(shell, &mut Args::command(), "cewl-rs", &mut io::stdout());
        return Ok(());
    }
    if args.man {
        clap_mangen::Man::new(Args::command()).render(&mut io::stdout())?;
        return Ok(());
    }

    let cfg = args.to_config()?;
    let result = crawl::crawl(&cfg).await?;
    if result.pages.is_empty() {
        bail!("no pages could be fetched from {}", cfg.start);
    }

    if cfg.verbose {
        eprintln!(
            "{} pages, {} unique words, {} emails",
            result.pages.len(),
            result.words.len(),
            result.emails.len()
        );
    }

    let mut out: Box<dyn Write> = match &args.output {
        Some(path) => Box::new(BufWriter::new(
            File::create(path).with_context(|| format!("can't create {}", path.display()))?,
        )),
        None => Box::new(BufWriter::new(io::stdout().lock())),
    };

    // --email-file implies -e; the emails then go only to that file.
    let emails = args.email || args.email_file.is_some();
    if args.json {
        output::write_json(&mut out, &result, emails && args.email_file.is_none())?;
    } else {
        output::write_words(&mut out, &result, args.count)?;
    }
    out.flush()?;
    drop(out);

    if !emails {
        return Ok(());
    }
    match &args.email_file {
        Some(path) => {
            let mut f = BufWriter::new(
                File::create(path).with_context(|| format!("can't create {}", path.display()))?,
            );
            output::write_emails(&mut f, &result)?;
            f.flush()?;
        }
        None if args.json => {}
        None => {
            let mut stdout = io::stdout().lock();
            if args.output.is_none() {
                writeln!(stdout, "\nEmail addresses found:")?;
            }
            output::write_emails(&mut stdout, &result)?;
        }
    }
    Ok(())
}
