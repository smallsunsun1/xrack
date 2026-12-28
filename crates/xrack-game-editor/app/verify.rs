//! Fixed, non-interactive checks for the Studio launcher and trusted DevTools jobs.
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use xrack_assets::cook::CookIndex;
use xrack_game_editor as studio;

#[derive(clap::Subcommand)]
pub(super) enum Check {
    /// Decode each WAV in one directory through Studio's actual audio backend.
    Audio {
        #[arg(long)]
        directory: PathBuf,
    },
    /// Check a complete installation against a Cook index. No files are installed.
    Cook {
        #[arg(long)]
        index: PathBuf,
        #[arg(long)]
        installed: PathBuf,
        #[arg(long)]
        previous: Option<PathBuf>,
    },
    /// Record an isolated fixed-step trial, then verify it against a fresh world.
    Trial {
        #[arg(long)]
        project: PathBuf,
        #[arg(long)]
        input: Option<PathBuf>,
        #[arg(long, requires = "input")]
        scene: Option<String>,
        #[arg(long, value_parser=clap::value_parser!(u32).range(1..=160))]
        steps: u32,
    },
}

impl Check {
    pub(super) fn run(&self, profile: &studio::GameProfile) -> Result<(), String> {
        let result = match self {
            Self::Audio { directory } => audio(directory),
            Self::Cook {
                index,
                installed,
                previous,
            } => cook(index, installed, previous.as_deref()),
            Self::Trial {
                project,
                input,
                scene,
                steps,
            } => trial(profile, project, input.as_deref(), scene.as_deref(), *steps),
        };
        let report = result.unwrap_or_else(|e| json!({"passed":false,"message":e.to_string()}));
        println!("{report}");
        if report["passed"] == true {
            Ok(())
        } else {
            Err("Verification failed".into())
        }
    }
}

fn audio(directory: &Path) -> io::Result<Value> {
    let mut files = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
        {
            continue;
        }
        if !entry.file_type()?.is_file() || files.len() >= 10000 {
            return Err(io::Error::other("Expected up to 10000 regular WAV files"));
        }
        files.push(path);
    }
    if files.is_empty() {
        return Err(io::Error::other("No WAV files found"));
    }
    files.sort();
    let mut failures = Vec::new();
    let mut total = 0u64;
    let mut frames = 0u64;
    let mut errors = 0;
    let mut longest = 0u64;
    let mut largest = None;
    for path in &files {
        total += path.metadata()?.len();
        let mut count = 0u64;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if let Err(err) = xrack_media::decode_effect_blocks(path, |block| {
            count += (block.len() / 2) as u64;
            Ok(())
        }) {
            errors += 1;
            if failures.len() < 32 {
                failures
                    .push(json!({"file":name,"message":err.chars().take(256).collect::<String>()}));
            }
        } else {
            frames += count;
            if count > longest {
                longest = count;
                largest = Some(name);
            }
        }
    }
    Ok(
        json!({"passed":errors==0,"files":files.len(),"errors":errors,"failures":failures,
        "truncated":errors>failures.len(),"bytes":total,"sampleRate":48000,"decodedFrames":frames,
        "longestFile":largest,"longestFrames":longest,"deviceOutputTested":false}),
    )
}

fn cook(index: &Path, installed: &Path, previous: Option<&Path>) -> io::Result<Value> {
    let target = CookIndex::read(index)?;
    target.verify(installed)?;
    let changes = previous
        .map(CookIndex::read)
        .transpose()?
        .map(|old| target.changed_keys(&old));
    Ok(
        json!({"passed":true,"files":target.file_count(),"profile":target.profile(),
        "changedCount":changes.as_ref().map(|c|c.len()),
        "changedKeys":changes.as_ref().map(|c|c.iter().take(32).collect::<Vec<_>>()),
        "publisherVerified":false}),
    )
}

fn trial(
    profile: &studio::GameProfile,
    project: &Path,
    input: Option<&Path>,
    scene: Option<&str>,
    steps: u32,
) -> io::Result<Value> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("trial.xrreplay");
    if let Some(input) = input {
        studio::record_input_replay_with_mode(
            project,
            &file,
            input,
            steps,
            scene,
            profile,
            studio::play::ReplayMode::Strict,
        )?;
    } else {
        studio::record_replay_with_profile(project, &file, steps, profile)?;
    }
    let tick = studio::verify_replay_with_profile(project, &file, profile)?;
    Ok(
        json!({"passed":true,"requestedSteps":steps,"verifiedTick":tick.to_string(),
        "input":input.is_some(),"scene":scene,"replayBytes":file.metadata()?.len()}),
    )
}
