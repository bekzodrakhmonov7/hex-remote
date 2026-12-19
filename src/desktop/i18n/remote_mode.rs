//! Transcription mode's Remote strings: the listener status with no Remote
//! server paired.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("No server paired", ["Brak sparowanego serwera", "未配对服务器", "ペアリング済みのサーバーなし", "Kein Server gekoppelt", "No hay ningún servidor vinculado", "Немає спареного сервера"]),
];

pub(super) const FRENCH: &[(&str, &str)] = &[("No server paired", "Aucun serveur associé")];

pub(super) const PORTUGUESE: &[(&str, &str)] =
    &[("No server paired", "Nenhum servidor emparelhado")];

pub(super) const RUSSIAN: &[(&str, &str)] = &[("No server paired", "Нет сопряжённого сервера")];

pub(super) const HUNGARIAN: &[(&str, &str)] = &[("No server paired", "Nincs párosított szerver")];

pub(super) const TURKISH: &[(&str, &str)] = &[("No server paired", "Eşleştirilmiş sunucu yok")];
