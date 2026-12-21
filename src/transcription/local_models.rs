//! The speech Models Hex downloaded to this device (`GLOSSARY.md`): every
//! catalog Model's weights in Hex's own models folder, and the speech
//! detector's. Switching from Local to Remote keeps them; Settings ›
//! General's Delete local models moves them all to the Trash. Imports and
//! files Hex found from other apps are the person's own, so they are never
//! listed or deleted here.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use color_eyre::eyre::Result;

use super::definitions::{MODELS, ModelRuntime};
use super::models::{SPEECH_DETECTOR_ARTIFACT, models_dir, remove_installed_at_with};

/// Each downloaded Model's weights path, with its half-finished download's
/// in place of weights not yet complete.
fn downloaded_in(directory: &Path) -> Vec<PathBuf> {
    let catalog = MODELS.iter().filter_map(|model| match &model.runtime {
        ModelRuntime::Gguf(artifact) => Some(artifact.local_name().to_owned()),
        ModelRuntime::AppleSpeech => None,
    });
    let names: BTreeSet<String> = catalog
        .chain([SPEECH_DETECTOR_ARTIFACT.local_name().to_owned()])
        .collect();
    names
        .into_iter()
        .map(|name| directory.join(name))
        .filter(|path| path.is_file() || partial(path).is_file())
        .collect()
}

fn partial(path: &Path) -> PathBuf {
    path.with_extension("gguf.partial")
}

/// The bytes Hex's downloaded Models take on this device; 0 when none.
pub(crate) fn downloaded_bytes() -> u64 {
    let Ok(directory) = models_dir() else {
        return 0;
    };
    downloaded_in(&directory)
        .iter()
        .flat_map(|path| [path.clone(), partial(path)])
        .filter_map(|file| std::fs::metadata(file).ok())
        .map(|metadata| metadata.len())
        .sum()
}

/// Delete local models: moves every downloaded Model, its verification
/// receipt, and any half-finished download to the Trash. Refuses while a
/// download owns the folder.
pub(crate) fn delete_all() -> Result<()> {
    delete_all_with(crate::meeting::move_to_trash)
}

/// [`delete_all`] with the Trash handed in, so a test reads every file it
/// would have moved.
fn delete_all_with(mut move_to_trash: impl FnMut(&Path) -> Result<()>) -> Result<()> {
    let directory = models_dir()?;
    for path in downloaded_in(&directory) {
        remove_installed_at_with(&path, &mut move_to_trash)?;
    }
    tracing::info!("deleted local transcription models");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::models::{TranscriptionModelId, definition, set_test_models_dir};

    struct ModelsDir(PathBuf);

    impl ModelsDir {
        fn new(tag: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("hex-local-models-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            set_test_models_dir(Some(path.clone()));
            Self(path)
        }
    }

    impl Drop for ModelsDir {
        fn drop(&mut self) {
            set_test_models_dir(None);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn weights(folder: &ModelsDir, id: TranscriptionModelId) -> PathBuf {
        let ModelRuntime::Gguf(artifact) = &definition(id).runtime else {
            panic!("{id:?} has no weights");
        };
        folder.0.join(artifact.local_name())
    }

    #[test]
    fn delete_local_models_trashes_every_downloaded_model_and_nothing_else() {
        let folder = ModelsDir::new("delete");
        let parakeet = weights(&folder, TranscriptionModelId::ParakeetV3);
        let whisper = weights(&folder, TranscriptionModelId::WhisperLargeV3Turbo);
        let detector = folder.0.join(SPEECH_DETECTOR_ARTIFACT.local_name());
        let own = folder.0.join("my-notes.txt");
        std::fs::write(&parakeet, b"weights").unwrap();
        std::fs::write(partial(&whisper), b"half").unwrap();
        std::fs::write(&detector, b"vad").unwrap();
        std::fs::write(&own, b"mine").unwrap();
        assert_eq!(downloaded_bytes(), 7 + 4 + 3);

        let mut trashed = Vec::new();
        delete_all_with(|file| {
            trashed.push(file.to_path_buf());
            std::fs::remove_file(file).map_err(Into::into)
        })
        .unwrap();

        trashed.sort();
        let mut expected = vec![parakeet.clone(), partial(&whisper), detector.clone()];
        expected.sort();
        assert_eq!(trashed, expected);
        assert!(!parakeet.exists() && !partial(&whisper).exists() && !detector.exists());
        assert!(own.exists(), "a file that is no Model stays");
        assert_eq!(downloaded_bytes(), 0);
    }

    #[test]
    fn an_empty_models_folder_has_nothing_to_delete() {
        let _folder = ModelsDir::new("empty");
        assert_eq!(downloaded_bytes(), 0);
        delete_all_with(|file| panic!("trashed {}", file.display())).unwrap();
    }
}
