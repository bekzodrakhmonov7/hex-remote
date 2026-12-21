//! Settings › General's Transcription row: the paired Remote server with
//! Forget this server, the local Models with Delete local models, and the
//! Pair sheet On my server opens when no server is paired.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("Paired server", ["Sparowany serwer", "已配对的服务器", "ペアリング済みのサーバー", "Gekoppelter Server", "Servidor vinculado", "Спарений сервер"]),
    ("Forget this server", ["Zapomnij ten serwer", "忘记此服务器", "このサーバーを削除", "Diesen Server vergessen", "Olvidar este servidor", "Забути цей сервер"]),
    ("Local models", ["Modele lokalne", "本地模型", "ローカルモデル", "Lokale Modelle", "Modelos locales", "Локальні моделі"]),
    ("{} on this device", ["{} na tym urządzeniu", "此设备上占用 {}", "このデバイス上に {}", "{} auf diesem Gerät", "{} en este dispositivo", "{} на цьому пристрої"]),
    ("Delete local models", ["Usuń modele lokalne", "删除本地模型", "ローカルモデルを削除", "Lokale Modelle löschen", "Eliminar modelos locales", "Видалити локальні моделі"]),
    ("Pair with your server", ["Sparuj z serwerem", "与你的服务器配对", "サーバーとペアリング", "Mit deinem Server koppeln", "Vincular con tu servidor", "Спарити з сервером"]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Paired server", "Serveur associé"),
    ("Forget this server", "Oublier ce serveur"),
    ("Local models", "Modèles locaux"),
    ("{} on this device", "{} sur cet appareil"),
    ("Delete local models", "Supprimer les modèles locaux"),
    ("Pair with your server", "Associer à votre serveur"),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Paired server", "Servidor emparelhado"),
    ("Forget this server", "Esquecer este servidor"),
    ("Local models", "Modelos locais"),
    ("{} on this device", "{} neste dispositivo"),
    ("Delete local models", "Apagar modelos locais"),
    ("Pair with your server", "Emparelhar com o seu servidor"),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Paired server", "Сопряжённый сервер"),
    ("Forget this server", "Забыть этот сервер"),
    ("Local models", "Локальные модели"),
    ("{} on this device", "{} на этом устройстве"),
    ("Delete local models", "Удалить локальные модели"),
    ("Pair with your server", "Сопряжение с сервером"),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Paired server", "Párosított szerver"),
    ("Forget this server", "Szerver elfelejtése"),
    ("Local models", "Helyi modellek"),
    ("{} on this device", "{} ezen az eszközön"),
    ("Delete local models", "Helyi modellek törlése"),
    ("Pair with your server", "Párosítás a szerverrel"),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Paired server", "Eşlenmiş sunucu"),
    ("Forget this server", "Bu sunucuyu unut"),
    ("Local models", "Yerel modeller"),
    ("{} on this device", "Bu cihazda {}"),
    ("Delete local models", "Yerel modelleri sil"),
    ("Pair with your server", "Sunucunuzla eşleyin"),
];
