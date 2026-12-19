//! `hex serve`'s Models: what a Paired device may choose, and the change of
//! Server-wide model one asked for (`GLOSSARY.md`). The server downloads and
//! verifies the Model, then its one engine switches to it, so every Paired
//! device dictates with it from then on. A newer choice replaces one still
//! under way; the device follows along by asking for the list again.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use super::protocol::{Preparing, ServerModel, Stage};
use crate::transcription::engine::TranscriptionEngine;
use crate::transcription::models::{
    self as transcription_models, ModelPreparationStage, ModelRef, TranscriptionModelId,
    TranscriptionSelection,
};

/// Where `hex serve` finds its Models and puts their files: this computer's
/// catalog ([`Disk`]), or a test's stand-in that downloads nothing.
pub(crate) trait Catalog: Send + Sync {
    /// The Models a device may choose while the server speaks `language`,
    /// in the picker's order.
    fn models(&self, language: &str) -> Vec<ServerModel>;

    /// Downloads and verifies `selection`'s Model on this computer,
    /// reporting through `progress` as the local preparation worker does.
    fn prepare(
        &self,
        selection: &TranscriptionSelection,
        progress: &Progress,
    ) -> Result<(), String>;

    /// Remembers `selection` as the Server-wide model for the next start.
    fn chosen(&self, selection: &TranscriptionSelection);
}

/// How a change of Server-wide model is going.
pub(crate) struct Progress {
    pub(crate) canceled: AtomicBool,
    pub(crate) downloaded: AtomicU64,
    pub(crate) stage: AtomicU8,
}

impl Progress {
    fn new() -> Self {
        Self {
            canceled: AtomicBool::new(false),
            downloaded: AtomicU64::new(0),
            stage: AtomicU8::new(ModelPreparationStage::Downloading as u8),
        }
    }

    fn canceled(&self) -> bool {
        self.canceled.load(Ordering::Acquire)
    }
}

/// This computer's catalog: the picker's built-in Models, downloaded to the
/// models folder `hex serve`'s Local mode uses.
pub(crate) struct Disk;

impl Catalog for Disk {
    fn models(&self, language: &str) -> Vec<ServerModel> {
        transcription_models::picker_models(language)
            .into_iter()
            .filter_map(|(model, _)| match model {
                ModelRef::Static(model) if model.runtime.is_gguf() => Some(model),
                _ => None,
            })
            .map(|model| ServerModel {
                id: model.id.as_str().to_owned(),
                name: model.name.to_string(),
                bytes: model.download_bytes(),
                installed: transcription_models::is_installed(model, language),
            })
            .collect()
    }

    fn prepare(
        &self,
        selection: &TranscriptionSelection,
        progress: &Progress,
    ) -> Result<(), String> {
        (|| -> color_eyre::Result<()> {
            crate::transcription::mode::ensure_local_downloads()?;
            let model = transcription_models::validate(selection)?;
            transcription_models::download_with_stage_progress(
                &model,
                &progress.canceled,
                &progress.downloaded,
                &progress.stage,
            )
            .map(drop)
        })()
        .map_err(|error| format!("{error:#}"))
    }

    fn chosen(&self, selection: &TranscriptionSelection) {
        let saved = crate::app_settings::AppSettings::load().and_then(|before| {
            let mut after = before.clone();
            after.transcription = selection.clone();
            before.update(&after)
        });
        if let Err(error) = saved {
            tracing::warn!(error = %format!("{error:#}"), "hex serve couldn't save the Server-wide model");
        }
    }
}

/// A change of Server-wide model under way.
struct Choice {
    selection: TranscriptionSelection,
    total: Option<u64>,
    progress: Arc<Progress>,
}

#[derive(Default)]
struct State {
    /// The Server-wide model: the engine's at start, then each choice once
    /// its Model is here.
    served: Option<TranscriptionSelection>,
    choice: Option<Choice>,
    error: Option<String>,
}

/// The Server-wide model and its change under way.
pub(super) struct Models {
    catalog: Arc<dyn Catalog>,
    engine: Arc<TranscriptionEngine>,
    state: Arc<Mutex<State>>,
}

/// Why a choice can't start.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Unchosen {
    UnknownModel,
}

impl Models {
    pub(super) fn new(catalog: Arc<dyn Catalog>, engine: Arc<TranscriptionEngine>) -> Self {
        let state = State {
            served: engine.held_selection(),
            ..State::default()
        };
        Self {
            catalog,
            engine,
            state: Arc::new(Mutex::new(state)),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// The Server-wide model, even while a failed load leaves the engine
    /// holding none.
    pub(super) fn served(&self) -> Option<TranscriptionSelection> {
        self.lock().served.clone()
    }

    /// The language the server lists and chooses Models for.
    fn language(&self) -> String {
        self.served()
            .map_or_else(|| "en".to_owned(), |selection| selection.language)
    }

    /// The Models, the Server-wide model, and the change under way.
    pub(super) fn list(&self, name: &str, devices: usize) -> super::protocol::ServerModels {
        let language = self.language();
        let models = self.catalog.models(&language);
        let state = self.lock();
        super::protocol::ServerModels {
            name: name.to_owned(),
            devices,
            selected: state
                .served
                .as_ref()
                .map(|selection| selection.model.as_str().to_owned()),
            language,
            models,
            preparing: state.choice.as_ref().map(|choice| Preparing {
                model: choice.selection.model.as_str().to_owned(),
                stage: match ModelPreparationStage::load(&choice.progress.stage) {
                    ModelPreparationStage::Downloading => Stage::Downloading,
                    ModelPreparationStage::Verifying => Stage::Verifying,
                    ModelPreparationStage::Loading => Stage::Loading,
                },
                downloaded_bytes: choice.progress.downloaded.load(Ordering::Relaxed),
                total_bytes: choice.total,
            }),
            error: state.error.clone(),
        }
    }

    /// Starts making `model` the Server-wide model, in the server's language
    /// when the model speaks it and its own otherwise; a choice still under
    /// way stops. Returns at once: [`Self::list`] reports how it goes.
    pub(super) fn choose(&self, model: &str) -> Result<(), Unchosen> {
        let language = self.language();
        let listed = self
            .catalog
            .models(&language)
            .into_iter()
            .find(|listed| listed.id == model)
            .ok_or(Unchosen::UnknownModel)?;
        let id: TranscriptionModelId = model.parse().map_err(|_| Unchosen::UnknownModel)?;
        let definition = transcription_models::definition(id);
        let language = if definition.supports_language(&language) {
            language
        } else {
            definition.default_language().to_owned()
        };
        let selection = TranscriptionSelection {
            model: id,
            language,
        };
        let progress = Arc::new(Progress::new());
        {
            let mut state = self.lock();
            if let Some(previous) = state.choice.take() {
                previous.progress.canceled.store(true, Ordering::Release);
            }
            state.error = None;
            state.choice = Some(Choice {
                selection: selection.clone(),
                total: listed.bytes,
                progress: progress.clone(),
            });
        }
        tracing::info!(model = %model, "hex serve is changing the Server-wide model");
        let catalog = self.catalog.clone();
        let engine = self.engine.clone();
        let state = self.state.clone();
        let spawned = std::thread::Builder::new()
            .name("hex-serve-model".into())
            .spawn({
                let progress = progress.clone();
                move || switch(&*catalog, &engine, &state, &selection, &progress)
            });
        if let Err(error) = spawned {
            let mut state = self.lock();
            finish(
                &mut state,
                &progress,
                Err(format!("couldn't start: {error}")),
            );
        }
        Ok(())
    }
}

/// Prepares `selection`, then has the engine switch to it. Only the newest
/// choice reaches the engine: the check and the switch happen under the
/// lock a newer choice takes to stop this one, and the engine runs its
/// commands in order.
fn switch(
    catalog: &dyn Catalog,
    engine: &TranscriptionEngine,
    state: &Mutex<State>,
    selection: &TranscriptionSelection,
    progress: &Progress,
) {
    let prepared = catalog.prepare(selection, progress);
    let reload = {
        let mut state = lock(state);
        if progress.canceled() {
            return;
        }
        if let Err(error) = prepared {
            finish(&mut state, progress, Err(error));
            return;
        }
        ModelPreparationStage::Loading.store(&progress.stage);
        state.served = Some(selection.clone());
        engine.reload(selection.clone())
    };
    let loaded = match reload {
        Ok(reply) => reply
            .recv()
            .unwrap_or_else(|_| Err("the transcription engine stopped".into())),
        Err(error) => Err(format!("{error:#}")),
    };
    let mut state = lock(state);
    // Saved under the lock, and only while still the newest choice, so an
    // older choice's save can't land after a newer one's.
    if loaded.is_ok() && current(&state, progress) {
        catalog.chosen(selection);
    }
    finish(&mut state, progress, loaded);
}

fn current(state: &State, progress: &Progress) -> bool {
    state
        .choice
        .as_ref()
        .is_some_and(|choice| std::ptr::eq(Arc::as_ptr(&choice.progress), progress))
}

/// Ends the choice `progress` belongs to, unless a newer one replaced it.
fn finish(state: &mut State, progress: &Progress, result: Result<(), String>) {
    if !current(state, progress) {
        return;
    }
    state.choice = None;
    match result {
        Ok(()) => tracing::info!("hex serve changed the Server-wide model"),
        Err(error) => {
            tracing::warn!(%error, "hex serve couldn't change the Server-wide model");
            state.error = Some(error);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}
