//! Command line for the waiting, demo, and live log modes.

use std::path::PathBuf;

use crate::draft::PACK_SIZE;

pub const USAGE: &str = "\
Usage: mtga_app [options]

Options:
  --demo <dataset.json>  Run a demo draft over this dataset file (random packs)
  --log <Player.log>     Watch an Arena log without writing to it; requires
                         --state-dir and cannot be combined with --demo
  --state-dir <DIR>      Separate scratch/data folder for Rust live draft state
  --overlay             Use the compact draft view and a distinct Wayland app ID
  --pool <N>             Cards already picked when the demo starts (default 6)
  --seed <N>             Seed for the demo's random packs (default: from the clock)
  --sets-dir <DIR>       Folder with dataset files (default: the demo file's folder,
                         or no local data)
  -h, --help             Show this help";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Args {
    pub demo: Option<PathBuf>,
    pub log: Option<PathBuf>,
    pub state_dir: Option<PathBuf>,
    pub overlay: bool,
    pub pool: Option<usize>,
    pub seed: Option<u64>,
    pub sets_dir: Option<PathBuf>,
    pub help: bool,
}

pub const DEFAULT_POOL: usize = 6;

impl Args {
    /// Parse the arguments after the program name.
    pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Self, String> {
        let mut parsed = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
            match arg.as_str() {
                "--demo" => parsed.demo = Some(value("--demo")?.into()),
                "--log" => parsed.log = Some(value("--log")?.into()),
                "--state-dir" => parsed.state_dir = Some(value("--state-dir")?.into()),
                "--overlay" => parsed.overlay = true,
                "--sets-dir" => parsed.sets_dir = Some(value("--sets-dir")?.into()),
                "--pool" => {
                    let n: usize = value("--pool")?
                        .parse()
                        .map_err(|_| "--pool needs a number".to_string())?;
                    parsed.pool = Some(n.min(PACK_SIZE * 3));
                }
                "--seed" => {
                    parsed.seed = Some(
                        value("--seed")?
                            .parse()
                            .map_err(|_| "--seed needs a number".to_string())?,
                    );
                }
                "-h" | "--help" => parsed.help = true,
                other => return Err(format!("unknown argument {other}")),
            }
        }
        if !parsed.help {
            if parsed.log.is_some() {
                if parsed.demo.is_some() || parsed.pool.is_some() || parsed.seed.is_some() {
                    return Err("--log cannot be combined with demo options".into());
                }
                if parsed.state_dir.is_none() {
                    return Err("--log requires a separate --state-dir".into());
                }
            } else if parsed.state_dir.is_some() {
                return Err("--state-dir is only used with --log".into());
            }
        }
        Ok(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn no_arguments() {
        assert_eq!(parse(&[]).unwrap(), Args::default());
    }

    #[test]
    fn demo_with_options() {
        let args = parse(&["--demo", "a.json", "--pool", "99", "--seed", "7"]).unwrap();
        assert_eq!(args.demo, Some("a.json".into()));
        assert_eq!(args.pool, Some(42), "clamped to a full draft");
        assert_eq!(args.seed, Some(7));
    }

    #[test]
    fn errors() {
        assert!(parse(&["--demo"]).is_err());
        assert!(parse(&["--pool", "x"]).is_err());
        assert!(parse(&["--nope"]).is_err());
        assert!(parse(&["--help"]).unwrap().help);
    }

    #[test]
    fn live_mode_requires_separate_state_and_rejects_demo_options() {
        assert!(parse(&["--log", "Player.log"]).is_err());
        assert!(parse(&["--state-dir", "rust-state"]).is_err());
        assert!(parse(&["--log", "a", "--state-dir", "b", "--demo", "c"]).is_err());
        let args = parse(&[
            "--log",
            "Player.log",
            "--state-dir",
            "rust-state",
            "--overlay",
        ])
        .unwrap();
        assert_eq!(args.log, Some("Player.log".into()));
        assert_eq!(args.state_dir, Some("rust-state".into()));
        assert!(args.overlay);
    }
}
