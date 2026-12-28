//! Copy only the explicitly declared runtime files into a portable directory.
//! Each large resource has an independent action and outlives its input path.
use std::{env, fs, io, path::PathBuf};

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    while let Some(source) = args.next() {
        let target = args.next().map(PathBuf::from).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "missing staging destination")
        })?;
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir)?;
        }
        let expected = fs::metadata(&source)?.len();
        if fs::copy(&source, &target)? != expected {
            return Err(io::Error::other(format!(
                "incomplete copy to {}",
                target.display()
            )));
        }
    }
    Ok(())
}
