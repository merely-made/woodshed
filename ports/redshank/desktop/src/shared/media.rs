use super::*;

impl<M: RecordMere> Shared<M> {
    pub(super) fn scope_media(&self, legacy: Option<&Path>) -> Result<(), String> {
        let mut local = self.local();
        let file = &mut local.file;
        let legacy = legacy.filter(|_| !file.scoped_media && self.path.is_file());
        let cache = self.data_root.join("cache");
        for download in file.device.downloads.values_mut() {
            let path = Path::new(&download.path);
            if path.parent() == Some(cache.as_path()) {
                continue;
            }
            let root = legacy.ok_or("A cached item belongs to a different listening library")?;
            let name = path.file_name().ok_or("Invalid cached item")?;
            if path.parent() != Some(root.join("cache").as_path())
                || path.extension().and_then(|x| x.to_str()) != Some("audio")
            {
                return Err("This audio is outside the old listening cache".into());
            }
            let destination = cache.join(name);
            if path.try_exists().map_err(|e| e.to_string())? {
                migrate(
                    path,
                    &destination,
                    download.representation.complete_digest.as_deref(),
                )?;
            }
            download.path = destination.to_str().ok_or("Invalid cache path")?.to_owned();
        }
        if let Some(root) = legacy {
            for (blob, _) in voices(&self.kept.shown())? {
                let path = voice::LocalVoiceCapture::blob_path(root, &blob)?;
                if path.try_exists().map_err(|e| e.to_string())? {
                    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                    voice::keep_blob(&self.data_root, &blob, &bytes)?;
                }
            }
        }
        file.scoped_media = true;
        if legacy.is_some() {
            self.write(file)?;
        }
        Ok(())
    }
}

fn migrate(from: &Path, to: &Path, digest: Option<&str>) -> Result<(), String> {
    let mut hash = blake3::Hasher::new();
    hash.update_reader(std::fs::File::open(from).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let hex = hash.finalize().to_hex();
    if from.file_stem().and_then(|s| s.to_str()) != Some(hex.as_str())
        || digest.is_some_and(|d| d != format!("blake3:{hex}"))
    {
        return Err("The cached audio does not match its recording".into());
    }
    std::fs::create_dir_all(to.parent().ok_or("No cache directory")?).map_err(|e| e.to_string())?;
    std::fs::copy(from, to).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_audio_is_copied_only_to_the_owner_after_a_verified_match() {
        let root = tempfile::tempdir().unwrap();
        let bytes = b"kept audio";
        let hash = blake3::hash(bytes).to_hex();
        let original = root.path().join(format!("{hash}.audio"));
        std::fs::write(&original, bytes).unwrap();
        let scoped = root.path().join("personal/cache/key.audio");
        assert!(migrate(&original, &scoped, Some("blake3:wrong")).is_err());
        assert!(!scoped.exists());
        migrate(&original, &scoped, Some(&format!("blake3:{hash}"))).unwrap();
        assert_eq!(std::fs::read(&original).unwrap(), bytes);
        assert_eq!(std::fs::read(&scoped).unwrap(), bytes);
    }
}
