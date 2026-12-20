//! Remote servers found on the local network, listed under the server's
//! address on the first launch's address step and in Settings' Pair sheet.
//! Picking one fills in its address; the field still takes any address
//! typed, and a search that can't start or finds nothing only says so
//! (`docs/research/local-network-discovery.md`). A fresh search runs while
//! either screen shows, and a fixture never searches.

use rune::{El, Tx, col, text};

use super::controls::{ButtonKind, METRICS, Paint, card, described_row};
use super::lists::{row_button, section_label};
use super::{Ui, remote_onboarding, transcription_mode};
use crate::desktop::i18n::tr;
use crate::remote::discovery::{self, Found, Search};

/// The search and what it found, while a screen asks for an address.
#[derive(Default)]
pub(super) struct Discovery {
    search: Option<Search>,
    /// The search couldn't start; the person types the address.
    unavailable: bool,
    /// The servers shown.
    servers: Vec<Found>,
    /// A fixture's servers, shown without searching.
    fixture: bool,
}

/// Whether a screen asking for the server's address shows.
fn wanted(ui: &Ui) -> bool {
    remote_onboarding::asks_address(ui) || transcription_mode::pairing(ui)
}

/// Starts a search when a screen asks for an address and ends it when none
/// does; takes what the search found. True when the window changed.
pub(super) fn poll(ui: &mut Ui) -> bool {
    if ui.remote_setup.discovery.fixture {
        return false;
    }
    if !wanted(ui) {
        let discovery = &mut ui.remote_setup.discovery;
        let changed = discovery.search.is_some() || !discovery.servers.is_empty();
        *discovery = Discovery::default();
        return changed;
    }
    if ui.is_fixture() {
        return false;
    }
    let waker = ui.modes.waker.clone();
    let discovery = &mut ui.remote_setup.discovery;
    if discovery.search.is_none() && !discovery.unavailable {
        match discovery::search(move || {
            if let Some(wake) = &waker {
                wake();
            }
        }) {
            Ok(search) => discovery.search = Some(search),
            Err(error) => {
                tracing::info!(error = %format!("{error:#}"), "local network search unavailable");
                discovery.unavailable = true;
                return true;
            }
        }
    }
    let servers = discovery
        .search
        .as_ref()
        .map(Search::servers)
        .unwrap_or_default();
    if servers == discovery.servers {
        return false;
    }
    discovery.servers = servers;
    true
}

/// The servers found, each with Use, or why there are none yet. `picked`
/// runs after a pick filled in the address.
pub(super) fn list(ui: &Ui, p: Paint, key: &str, picked: fn(&mut Ui)) -> El {
    let discovery = &ui.remote_setup.discovery;
    let mut section = col()
        .key(key)
        .w(METRICS.reading_w)
        .gap(METRICS.label_gap)
        .child(section_label(p, "heading", tr("On this network")));
    if discovery.servers.is_empty() {
        let copy = if discovery.unavailable {
            tr("Couldn't look for servers on this network. Type the address instead.")
        } else {
            tr(
                "Looking for Hex servers on this network. If yours doesn't show up, type its address.",
            )
        };
        return section.child(
            text(copy)
                .key("status")
                .font(p.description())
                .color(p.muted())
                .wrap(),
        );
    }
    let rows = discovery
        .servers
        .iter()
        .enumerate()
        .map(|(index, server)| {
            let address = server.address.clone();
            described_row(
                p,
                &format!("found-server-{index}"),
                &server.name,
                Some((server.address.clone(), p.muted())),
                row_button(
                    p,
                    &format!("found-server-{index}-use"),
                    tr("Use"),
                    ButtonKind::Secondary,
                    move |ui: &mut Ui, _: &mut Tx| {
                        ui.remote_setup.address = rune::TextEdit::new(address.clone());
                        picked(ui);
                    },
                ),
            )
        })
        .collect();
    section = section.child(card(p, "servers", rows).w_full());
    section
}

/// A fixture's search: `servers` found, or with `None` a search that
/// couldn't start.
pub(super) fn fixture(ui: &mut Ui, servers: Option<Vec<Found>>) {
    ui.remote_setup.discovery = Discovery {
        search: None,
        unavailable: servers.is_none(),
        servers: servers.unwrap_or_default(),
        fixture: true,
    };
}

/// The server a fixture finds: Studio, at a documentation address.
pub(super) fn studio() -> Found {
    Found {
        name: "Studio".into(),
        address: "192.0.2.7".into(),
    }
}
