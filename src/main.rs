use std::fs::File;
use std::io::{self, BufWriter, Write};

use anyhow::{Context, Result};
use clap::Parser;

use cewl_rs::cli::Args;
use cewl_rs::{crawl, output};

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();
    let cfg = args.to_config()?;
    let result = crawl::crawl(&cfg).await?;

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

    if args.json {
        output::write_json(&mut out, &result, args.email)?;
        out.flush()?;
        return Ok(());
    }

    output::write_words(&mut out, &result, args.count)?;
    out.flush()?;
    drop(out);

    if args.email {
        match &args.email_file {
            Some(path) => {
                let mut f = BufWriter::new(
                    File::create(path)
                        .with_context(|| format!("can't create {}", path.display()))?,
                );
                output::write_emails(&mut f, &result)?;
                f.flush()?;
            }
            None => {
                let mut stdout = io::stdout().lock();
                if args.output.is_none() {
                    writeln!(stdout, "\nEmail addresses found:")?;
                }
                output::write_emails(&mut stdout, &result)?;
            }
        }
    }
    Ok(())
}
