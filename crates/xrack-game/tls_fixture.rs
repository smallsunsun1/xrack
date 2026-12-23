//! Generate short-lived, test-only PEM identities on the host with OpenSSL.
use std::{io, path::Path, process::Command};

fn tls(dir: &Path, args: &[&str]) -> io::Result<()> {
    let out = Command::new("openssl")
        .current_dir(dir)
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ));
    }
    Ok(())
}
pub fn generate(dir: &Path) -> io::Result<()> {
    for ca in ["root", "other"] {
        tls(
            dir,
            &[
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-days",
                "1",
                "-subj",
                &format!("/CN={ca}"),
                "-keyout",
                &format!("{ca}.key"),
                "-out",
                &format!("{ca}.pem"),
                "-addext",
                "basicConstraints=critical,CA:TRUE",
            ],
        )?;
    }
    for (id, issuer, role) in [
        ("server", "root", "serverAuth"),
        ("client", "root", "clientAuth"),
        ("observer", "root", "clientAuth"),
        ("east", "root", "clientAuth"),
        ("west", "root", "clientAuth"),
        ("stranger", "other", "clientAuth"),
    ] {
        let path = dir.join(id);
        std::fs::create_dir(&path)?;
        std::fs::copy(dir.join("root.pem"), path.join("ca.pem"))?;
        std::fs::write(
            path.join("extensions"),
            format!(
                "basicConstraints=CA:FALSE\nsubjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage={role}\n"
            ),
        )?;
        tls(
            &path,
            &[
                "req",
                "-new",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-subj",
                &format!("/CN={id}"),
                "-keyout",
                "key.pem",
                "-out",
                "csr",
            ],
        )?;
        tls(
            &path,
            &[
                "x509",
                "-req",
                "-in",
                "csr",
                "-CA",
                &format!("../{issuer}.pem"),
                "-CAkey",
                &format!("../{issuer}.key"),
                "-CAcreateserial",
                "-days",
                "1",
                "-extfile",
                "extensions",
                "-out",
                "cert.pem",
            ],
        )?;
    }
    Ok(())
}
