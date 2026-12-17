use clap::Parser;
use std::path::PathBuf;
use xrack::game::content::{Snapshot, studio::Project};

#[derive(Parser)]
struct Options {
    /// Directory containing scene.json or a new project destination.
    #[arg(long)]
    project: PathBuf,
    /// Create a new scene document without replacing an existing scene.
    #[arg(long,conflicts_with_all=["cook","inspect","install"])]
    init: bool,
    /// Produce a full bundle, or a patch when --base is present.
    #[arg(long,conflicts_with_all=["inspect","install"])]
    cook: bool,
    /// Directory containing the previous installed world.json.
    #[arg(long, requires = "cook")]
    base: Option<PathBuf>,
    /// Inspect a release.json and print its content digest without installing it.
    #[arg(long, conflicts_with = "install")]
    inspect: Option<PathBuf>,
    /// Apply a package to the project's installed directory.
    #[arg(long)]
    install: Option<PathBuf>,
    /// Reject a package if its manifest changed since review.
    #[arg(long, requires = "install")]
    digest: Option<String>,
    /// Target profile for the derived cache and release.
    #[arg(long, default_value = "desktop")]
    target: String,
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Options::parse();
    if args.init {
        use std::io::Write;
        let bytes = Project::default().encode()?;
        std::fs::create_dir_all(&args.project)?;
        let mut file = std::fs::File::create_new(args.project.join("scene.json"))?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    } else if let Some(source) = args.inspect {
        println!("{:#?}", Snapshot::inspect(&source)?);
    } else if let Some(source) = args.install {
        let review = Snapshot::inspect(&source)?;
        if args.digest.is_some_and(|key| key != review.digest) {
            return Err("unexpected release digest".into());
        }
        let snapshot = Snapshot::install(
            &source,
            &args.project.join("installed"),
            &args.target,
            &review,
        )?;
        println!(
            "Installed {} cells at {}",
            snapshot.cells().len(),
            snapshot.revision().unwrap_or_default()
        );
    } else if args.cook {
        let project = Project::load(&args.project.join("scene.json"))?;
        let base = args.base.map(Snapshot::open).transpose()?;
        let report = stage_tools::cook(&project, &args.project, &args.target, base.as_ref())?;
        println!("{report:#?}");
    } else {
        let (editor, _scope) = stage_tools::open(&args.project)?;
        xrack_platform_winit::run(editor)?;
    }
    Ok(())
}
