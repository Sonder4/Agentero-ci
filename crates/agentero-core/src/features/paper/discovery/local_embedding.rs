//! Content-addressed GGUF import and identity for managed embeddings.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub mod runtime;

pub const RUNTIME_RELEASE: &str = "b11474";
pub const GEMMA2_Q8_SHA256: &str =
    "2188ac1deca4b77dffefd603c2776a9d76d9d74ec01841392982ebb840b09135";
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const GEMMA2_Q8_PROJECTOR_SHA256: &str =
    "c4a8a52691ecef40618438928bdf9e68379b854e24166f292592353db0aab64f";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedModel {
    pub path: PathBuf,
    pub sha256: String,
}

pub fn inspect_model(path: &Path) -> io::Result<ImportedModel> {
    let path = path.canonicalize()?;
    let sha256 = verify_gguf(&path, &|| false)?;
    Ok(ImportedModel { path, sha256 })
}

/// Inspect or copy a GGUF into the installation. Originals stay available for rollback.
/// Copies become visible only after the destination has independently passed validation.
pub fn import_model(
    install_root: &Path,
    source: &Path,
    expected_sha256: Option<&str>,
    cancelled: impl Fn() -> bool,
) -> io::Result<ImportedModel> {
    let install_root = install_root.canonicalize()?;
    let source = source.canonicalize()?;
    if !source.is_file()
        || !source
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("gguf"))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "select a GGUF file",
        ));
    }
    let sha256 = verify_gguf(&source, &cancelled)?;
    if expected_sha256.is_some_and(|expected| !sha256.eq_ignore_ascii_case(expected)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "GGUF checksum mismatch",
        ));
    }
    let mut model_root = install_root;
    for segment in ["local-embedding", "models"] {
        model_root.push(segment);
        match fs::create_dir(&model_root) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        if model_root.canonicalize()? != model_root || !model_root.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "model directory is not within the installation",
            ));
        }
    }
    if source.starts_with(&model_root) {
        return Ok(ImportedModel {
            path: source,
            sha256,
        });
    }

    let path = model_root.join(format!("{sha256}.gguf"));
    let verify_existing = || -> io::Result<()> {
        if !fs::symlink_metadata(&path)?.is_file() || verify_gguf(&path, &cancelled)? != sha256 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "managed GGUF failed verification",
            ));
        }
        Ok(())
    };
    if path.try_exists()? {
        verify_existing()?;
    } else {
        let mut staged = tempfile::NamedTempFile::new_in(&model_root)?;
        let mut input = File::open(source)?;
        read_chunks(&mut input, &cancelled, |chunk| staged.write_all(chunk))?;
        staged.as_file().sync_all()?;
        if verify_gguf(staged.path(), &cancelled)? != sha256 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "GGUF changed during import",
            ));
        }
        check_cancelled(&cancelled)?;
        match staged.persist_noclobber(&path) {
            Ok(_) => {}
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => verify_existing()?,
            Err(error) => return Err(error.error),
        }
    }
    Ok(ImportedModel { path, sha256 })
}

/// Use as llama-server's alias and the recommendation cache model key.
/// Runtime, both files, and the probed dimension define the vector space.
pub fn model_identity(
    model: &ImportedModel,
    projector: Option<&ImportedModel>,
    dim: usize,
) -> String {
    let projector = projector.map_or("none", |entry| entry.sha256.as_str());
    format!(
        "local-llama.cpp-{RUNTIME_RELEASE}-{}-{projector}-{dim}",
        model.sha256
    )
}

fn check_cancelled(cancelled: &impl Fn() -> bool) -> io::Result<()> {
    if cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "GGUF import cancelled",
        ));
    }
    Ok(())
}

fn read_chunks(
    input: &mut File,
    cancelled: &impl Fn() -> bool,
    mut consume: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let mut buffer = vec![0; 256 * 1024];
    loop {
        check_cancelled(cancelled)?;
        let count = input.read(&mut buffer)?;
        if count == 0 {
            return Ok(());
        }
        consume(&buffer[..count])?;
    }
}

fn verify_gguf(path: &Path, cancelled: &impl Fn() -> bool) -> io::Result<String> {
    check_cancelled(cancelled)?;
    let mut input = File::open(path)?;
    let mut header = [0; 24];
    input.read_exact(&mut header)?;
    let version = u32::from_le_bytes(header[4..8].try_into().expect("four-byte version"));
    if &header[..4] != b"GGUF"
        || !matches!(version, 2 | 3)
        || input.metadata()?.len() <= header.len() as u64
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid GGUF header",
        ));
    }
    let mut digest = Sha256::new();
    digest.update(header);
    read_chunks(&mut input, cancelled, |chunk| {
        digest.update(chunk);
        Ok(())
    })?;
    Ok(hex::encode(digest.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_by_content_and_leaves_the_source_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("installed");
        fs::create_dir(&install).unwrap();
        let source = dir.path().join("fixture.gguf");
        let mut bytes = b"GGUF\x03\x00\x00\x00".to_vec();
        bytes.resize(25, 0);
        fs::write(&source, &bytes).unwrap();
        let model = import_model(&install, &source, None, || false).unwrap();
        assert_eq!(fs::read(&source).unwrap(), bytes);
        assert_eq!(fs::read(&model.path).unwrap(), bytes);
        assert_eq!(
            import_model(&install, &model.path, None, || false).unwrap(),
            model
        );
        assert_eq!(
            import_model(&install, &source, None, || false).unwrap(),
            model
        );
        assert!(import_model(&install, &source, Some("different"), || false).is_err());
        assert_eq!(
            import_model(&install, &source, None, || true)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
        assert_ne!(
            model_identity(&model, None, 768),
            model_identity(&model, None, 384)
        );
    }
}
