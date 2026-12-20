//! The first launch's choice of Transcription mode and the Remote steps
//! after it, drawn over the window before the first-run story
//! ([`onboarding_kit::live`]). "On this device" opens the story as always.
//! "On my server" shows how to start `hex serve`, takes the server's address
//! and its pairing code, pairs, and while the server has no Model ready
//! lists the server's Models to download there; then the story takes over
//! at its permissions and practice, which the server transcribes. Back on
//! every Remote step returns to the choice. Nothing downloads on this
//! device on these screens.
//!
//! [`onboarding_kit::live`]: super::onboarding_kit::live

use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

use rune::{El, TextEdit, Tx, col, row, text};
use rune_kit::TextInput;

use super::controls::{ButtonKind, METRICS, Paint, button, button_enabled, card};
use super::lists::{Tone, error_panel};
use super::onboarding_kit::landing::heading;
use super::{Request, Ui, onboarding, server_discovery, server_models};
use crate::app_settings::{RemoteServer, TranscriptionMode};
use crate::desktop::host::DesktopAction;
use crate::desktop::i18n::{tr, tr_fill};
use crate::desktop::onboarding::{Input, Step};

/// What the server runs, as the guide shows and copies it.
pub(super) const SERVE_COMMAND: &str = "hex serve";

/// The Remote steps' own state while the tour shows them.
pub(super) struct RemoteSetup {
    pub(super) address: TextEdit,
    pub(super) code: TextEdit,
    /// Settings › General's Transcription row while it asks or pairs.
    pub(super) row: super::transcription_mode::RowActions,
    /// Pairing under way, off the window's thread.
    pairing: Option<Receiver<Result<RemoteServer, String>>>,
    /// A fixture's Pairing, shown under way and never sent.
    fixture_pairing: bool,
    /// Why the last Pairing failed.
    pub(super) error: Option<String>,
    /// The guide's command was just copied.
    copied: bool,
    /// Servers found on the local network, while a screen asks for one.
    pub(super) discovery: super::server_discovery::Discovery,
}

impl Default for RemoteSetup {
    fn default() -> Self {
        Self {
            address: TextEdit::new(String::new()),
            code: TextEdit::new(String::new()),
            row: Default::default(),
            pairing: None,
            fixture_pairing: false,
            error: None,
            copied: false,
            discovery: Default::default(),
        }
    }
}

impl RemoteSetup {
    pub(super) fn pairing(&self) -> bool {
        self.pairing.is_some() || self.fixture_pairing
    }

    /// Drops a Pairing under way and the last one's error.
    pub(super) fn cancel_pairing(&mut self) {
        self.pairing = None;
        self.fixture_pairing = false;
        self.error = None;
    }
}

/// The tour's step while it is the choice or a Remote step.
fn step(ui: &Ui) -> Option<Step> {
    ui.tour
        .as_ref()
        .filter(|tour| tour.flow.choosing())
        .map(|tour| tour.flow.step())
}

/// Whether the tour asks for the server's address.
pub(super) fn asks_address(ui: &Ui) -> bool {
    step(ui) == Some(Step::RemoteAddress)
}

/// Whether the tour waits on the server's Model, so its download is
/// followed as the open picker follows it.
pub(super) fn picking_server_model(ui: &Ui) -> bool {
    step(ui) == Some(Step::RemoteModel)
}

/// Feeds the tour `input`, then opens the story once the tour reaches its
/// own steps.
fn input(ui: &mut Ui, input: Input) {
    onboarding::input(ui, input);
    open_story(ui);
}

fn open_story(ui: &mut Ui) {
    if ui.first_run.is_none() && ui.tour.as_ref().is_some_and(|tour| !tour.flow.choosing()) {
        super::onboarding_kit::live::open(ui);
    }
}

/// The tour's [`Effect::SetMode`](crate::desktop::onboarding::Effect):
/// saves the mode chosen. Back on Local the listener restarts on a local
/// model, as Use local instead does; on Remote it restarts once Pairing
/// gives it a server. Choosing what is saved changes nothing.
pub(super) fn set_mode(ui: &mut Ui, mode: TranscriptionMode) {
    if ui.settings.transcription_mode == mode {
        return;
    }
    if ui.update(|settings| settings.transcription_mode = mode) && mode == TranscriptionMode::Local
    {
        restart_listener(ui);
    }
}

pub(super) fn restart_listener(ui: &mut Ui) {
    ui.send(Request::Desktop(DesktopAction::StopListening));
    ui.send(Request::Desktop(DesktopAction::StartListening));
}

/// The tour's [`Effect::Pair`](crate::desktop::onboarding::Effect), and
/// Settings' Pair: pairs with the address and code entered, off the
/// window's thread. A fixture only shows it under way.
pub(super) fn pair(ui: &mut Ui) {
    if ui.remote_setup.pairing() {
        return;
    }
    ui.remote_setup.error = None;
    if ui.is_fixture() {
        ui.remote_setup.fixture_pairing = true;
        return;
    }
    let setup = &ui.remote_setup;
    let address = setup.address.text.trim().to_owned();
    let code = setup.code.text.trim().to_owned();
    let waker = ui.modes.waker.clone();
    let (sender, answer) = sync_channel(1);
    let spawned = std::thread::Builder::new()
        .name("hex-remote-pair".into())
        .spawn(move || {
            let paired = crate::remote::pair_this_device(&address, &code)
                .map_err(|error| format!("{error:#}"));
            let _ = sender.send(paired);
            if let Some(wake) = waker {
                wake();
            }
        });
    match spawned {
        Ok(_) => ui.remote_setup.pairing = Some(answer),
        Err(error) => ui.remote_setup.error = Some(error.to_string()),
    }
}

/// Pairing succeeded: the tour moves on, or Settings' Pair sheet closes.
/// Only the code step and the open sheet take it.
pub(super) fn paired(ui: &mut Ui, server: RemoteServer) {
    ui.remote_setup.fixture_pairing = false;
    if super::transcription_mode::pairing(ui) {
        return super::transcription_mode::paired(ui, server);
    }
    if step(ui) == Some(Step::RemoteCode) && save_pairing(ui, server) {
        input(ui, Input::Paired);
    }
}

/// Saves the server Pairing gave, so this device transcribes there from now
/// on. False, with the reason shown, when settings didn't save.
pub(super) fn save_pairing(ui: &mut Ui, server: RemoteServer) -> bool {
    let saved = ui.update(|settings| {
        settings.transcription_mode = TranscriptionMode::Remote;
        settings.remote_server = Some(server);
    });
    if !saved {
        ui.remote_setup.error = ui.error.take();
        return false;
    }
    ui.remote_setup.code = TextEdit::new(String::new());
    restart_listener(ui);
    true
}

/// Takes Pairing's answer, and opens the story once the tour reaches its
/// own steps (the server's Model became ready). True when the window
/// changed.
pub(super) fn poll(ui: &mut Ui) -> bool {
    let before = ui.first_run.is_some();
    open_story(ui);
    let answer = match ui.remote_setup.pairing.as_ref().map(Receiver::try_recv) {
        Some(Ok(answer)) => answer,
        Some(Err(TryRecvError::Disconnected)) => Err(tr("Failed").to_owned()),
        Some(Err(TryRecvError::Empty)) | None => return before != ui.first_run.is_some(),
    };
    ui.remote_setup.pairing = None;
    match answer {
        Ok(server) => paired(ui, server),
        Err(error) => ui.remote_setup.error = Some(error),
    }
    true
}

fn choose(mode: TranscriptionMode) -> impl Fn(&mut Ui, &mut Tx) + 'static {
    move |ui: &mut Ui, _| input(ui, Input::Choose(mode))
}

/// Back to the choice. A Pairing still under way is dropped, so its answer
/// never changes Transcription mode after the person chose again.
fn back(ui: &mut Ui, _: &mut Tx) {
    ui.remote_setup.cancel_pairing();
    input(ui, Input::Back);
}

fn next(ui: &mut Ui, _: &mut Tx) {
    if step(ui) == Some(Step::RemoteAddress) && ui.remote_setup.address.text.trim().is_empty() {
        return;
    }
    input(ui, Input::Continue);
}

fn copy_command(ui: &mut Ui, tx: &mut Tx) {
    tx.copy(SERVE_COMMAND.to_owned());
    ui.remote_setup.copied = true;
}

/// The choice or the Remote step over the whole window, while one shows.
pub(super) fn overlay(ui: &Ui, p: Paint) -> Option<El> {
    let step = step(ui)?;
    let page = match step {
        Step::RemoteGuide => guide(ui, p),
        Step::RemoteAddress => address(ui, p),
        Step::RemoteCode => code(ui, p),
        Step::RemoteModel => server_model(ui, p),
        _ => choice(p),
    };
    Some(
        col()
            .key("first-choice")
            .role("dialog")
            .label(tr("Setting up Hex"))
            .w_full()
            .h_full()
            .fill(p.k.c.bg_deep)
            .center()
            .absolute(0.0, 0.0)
            .on_press(|_: &mut Ui| {})
            .child(page),
    )
}

fn page(p: Paint, key: &str, title: &str, lead: &str, body: Vec<El>, actions: Vec<El>) -> El {
    col()
        .key(key)
        .w(METRICS.setup_w)
        .gap(METRICS.section_gap)
        .items_center()
        .child(heading(p, "heading", title, lead))
        .children(body)
        .child(
            row()
                .key("actions")
                .gap(METRICS.label_gap)
                .center_y()
                .children(actions),
        )
}

fn back_button(p: Paint) -> El {
    button(p, "remote-back", tr("Back"), ButtonKind::Secondary, back)
}

/// "On this device" or "On my server".
fn choice(p: Paint) -> El {
    let option = |key: &str, label: &str, detail: &str, kind, mode| {
        col()
            .key(key)
            .w(METRICS.copy_w)
            .gap(METRICS.label_gap)
            .items_center()
            .child(button(
                p,
                &format!("{key}-button"),
                label,
                kind,
                choose(mode),
            ))
            .child(note(p, "detail", detail))
    };
    let options = row()
        .key("choices")
        .gap(METRICS.section_gap)
        .child(option(
            "choose-local",
            tr("On this device"),
            tr("Hex downloads a speech model to this computer. Your voice never leaves it."),
            ButtonKind::Primary,
            TranscriptionMode::Local,
        ))
        .child(option(
            "choose-remote",
            tr("On my server"),
            tr("A computer you own runs Hex and transcribes for this one. Nothing downloads here."),
            ButtonKind::Secondary,
            TranscriptionMode::Remote,
        ));
    col()
        .key("choose")
        .gap(METRICS.gutter)
        .items_center()
        .child(heading(
            p,
            "heading",
            tr("Where should Hex transcribe?"),
            tr("Choose before anything downloads. You can change this later in Settings."),
        ))
        .child(options)
}

/// Install Hex on the server and run `hex serve`, with a copy button.
fn guide(ui: &Ui, p: Paint) -> El {
    let copy_label = if ui.remote_setup.copied {
        tr("Copied")
    } else {
        tr("Copy")
    };
    let command = row()
        .key("serve-command")
        .h(METRICS.row_h)
        .px(METRICS.row_px)
        .gap(METRICS.split_gap)
        .center_y()
        .child(
            text(SERVE_COMMAND)
                .key("command")
                .font(p.k.ty.mono)
                .color(p.text())
                .grow(1.0),
        )
        .child(button(
            p,
            "copy-serve-command",
            copy_label,
            ButtonKind::Secondary,
            copy_command,
        ));
    page(
        p,
        "remote-guide",
        tr("Set up your server"),
        tr(
            "On the computer that will transcribe, install Hex, then run this command. It shows the server's address and a pairing code.",
        ),
        vec![
            card(p, "serve-card", vec![command]).w_full(),
            note(
                p,
                "serve-note",
                tr("Keep it running. Your server keeps no audio or transcripts."),
            ),
        ],
        vec![
            back_button(p),
            button(
                p,
                "remote-continue",
                tr("Continue"),
                ButtonKind::Primary,
                next,
            )
            .default_button(),
        ],
    )
}

fn note(p: Paint, key: &str, copy: &str) -> El {
    text(copy)
        .key(key)
        .font(p.description())
        .color(p.muted())
        .align(rune::Align::Center)
        .wrap()
}

/// The address `hex serve` shows, typed or picked from the servers found
/// on the local network.
fn address(ui: &Ui, p: Paint) -> El {
    let entered = !ui.remote_setup.address.text.trim().is_empty();
    let field = TextInput::new(&ui.remote_setup.address)
        .placeholder("studio.local")
        .label(tr("Server address"))
        .width(Some(METRICS.reading_w))
        .on_edit(|ui: &mut Ui| &mut ui.remote_setup.address)
        .on_submit(next)
        .build(p.k)
        .key("server-address");
    page(
        p,
        "remote-address",
        tr("Enter your server's address"),
        tr("Type the address hex serve shows, such as studio.local or 192.168.1.20."),
        vec![
            field,
            server_discovery::list(ui, p, "found-servers", |ui| input(ui, Input::Continue)),
        ],
        vec![
            back_button(p),
            button_enabled(
                p,
                "remote-continue",
                tr("Continue"),
                ButtonKind::Primary,
                entered,
                next,
            )
            .default_button(),
        ],
    )
}

/// The pairing code `hex serve` shows, then Pairing.
fn code(ui: &Ui, p: Paint) -> El {
    let setup = &ui.remote_setup;
    let pairing = setup.pairing();
    let entered = !setup.code.text.trim().is_empty();
    let field = TextInput::new(&setup.code)
        .placeholder("123 456")
        .label(tr("Pairing code"))
        .width(Some(METRICS.reading_w))
        .invalid(setup.error.is_some())
        .on_edit(|ui: &mut Ui| &mut ui.remote_setup.code)
        .on_submit(next)
        .build(p.k)
        .key("pairing-code");
    let mut body = vec![field];
    if let Some(error) = &setup.error {
        body.push(
            error_panel(p, "pairing-error", tr("Couldn't pair"), error, Tone::Danger).w_full(),
        );
    }
    let pair_label = if pairing {
        tr("Pairing…")
    } else {
        tr("Pair")
    };
    page(
        p,
        "remote-code",
        tr("Enter the pairing code"),
        &tr_fill(
            "Type the 6-digit code hex serve shows. Hex pairs with {} once, and talks to it encrypted from then on.",
            setup.address.text.trim(),
        ),
        body,
        vec![
            back_button(p),
            button_enabled(
                p,
                "remote-pair",
                pair_label,
                ButtonKind::Primary,
                entered && !pairing,
                next,
            )
            .default_button(),
        ],
    )
}

/// The server's Models while it has none ready: picking one downloads it
/// there, and the tour moves on once it is ready.
fn server_model(ui: &Ui, p: Paint) -> El {
    let picker = &ui.server_models;
    let name = ui
        .settings
        .remote_server
        .as_ref()
        .map_or("", |server| server.name.as_str());
    let mut body = Vec::new();
    if let Some(error) = &picker.error {
        body.push(
            error_panel(
                p,
                "server-models-error",
                tr("Couldn't load the server's models"),
                error,
                Tone::Danger,
            )
            .w_full(),
        );
    }
    match &picker.list {
        Some(list) => {
            body.push(card(p, "server-models-list", server_models::rows(ui, p, list)).w_full())
        }
        None if picker.error.is_some() => body.push(button(
            p,
            "server-models-retry",
            tr("Try again"),
            ButtonKind::Secondary,
            |ui: &mut Ui, _| server_models::refresh(ui),
        )),
        None => {}
    }
    // Until the server answers, nothing says it has no model.
    let lead = if picker.list.is_some() {
        tr(
            "Your server has no speech model ready yet. Pick one and the server downloads it. This device downloads nothing.",
        )
    } else {
        tr("Asking your server for its models…")
    };
    page(
        p,
        "remote-model",
        &tr_fill("Choose a model for {}", name),
        lead,
        body,
        vec![back_button(p)],
    )
}

/// A first launch at the choice, nothing installed.
pub(super) fn fixture(ui: &mut Ui, at: Step) {
    ui.picker.installed = Some(Vec::new());
    let status = ui.platform.setup_status(false);
    ui.tour = Some(onboarding::Tour::choosing(status, &ui.platform));
    ui.first_run = None;
    if at == Step::Choose {
        return;
    }
    input(ui, Input::Choose(TranscriptionMode::Remote));
    if at == Step::RemoteGuide {
        return;
    }
    input(ui, Input::Continue);
    ui.remote_setup.address = TextEdit::new("studio.local".to_owned());
    server_discovery::fixture(ui, Some(vec![server_discovery::studio()]));
    if at == Step::RemoteAddress {
        return;
    }
    input(ui, Input::Continue);
    ui.remote_setup.code = TextEdit::new("482 913".to_owned());
    if at == Step::RemoteCode {
        return;
    }
    input(ui, Input::Continue);
    server_models::fixture_without_model(ui);
    let server = ui.settings.remote_server.clone();
    if let Some(server) = server {
        paired(ui, server);
    }
}

/// The address step where searching the local network couldn't start:
/// the address is typed.
pub(super) fn fixture_unsearchable(ui: &mut Ui) {
    fixture(ui, Step::RemoteAddress);
    server_discovery::fixture(ui, None);
}

/// Pairing refused, on the code step.
pub(super) fn fixture_refused(ui: &mut Ui) {
    fixture(ui, Step::RemoteCode);
    ui.remote_setup.error = Some(
        "That pairing code is wrong. Check the code `hex serve` printed and try again.".to_owned(),
    );
}
