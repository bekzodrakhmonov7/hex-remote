//! Transcription mode's Remote strings: the listener status with no Remote
//! server paired, Server unreachable (its status, tray, HUD notice, and the
//! prompt the dictation shortcut opens), and the server's Models.
//!
//! Not yet reviewed by native speakers, like their neighbouring tables.

/// Columns: Polish, Chinese (Simplified), Japanese, German, Spanish, Ukrainian.
#[rustfmt::skip]
pub(super) const TRANSLATIONS: &[(&str, [&str; 6])] = &[
    ("No server paired", ["Brak sparowanego serwera", "未配对服务器", "ペアリング済みのサーバーなし", "Kein Server gekoppelt", "No hay ningún servidor vinculado", "Немає спареного сервера"]),
    ("Server unreachable", ["Serwer nieosiągalny", "无法连接服务器", "サーバーに接続できません", "Server nicht erreichbar", "Servidor inaccesible", "Сервер недоступний"]),
    ("Hex Dictation: server unreachable", ["Dyktowanie Hex: serwer nieosiągalny", "Hex 听写：无法连接服务器", "Hex 音声入力: サーバーに接続できません", "Hex-Diktat: Server nicht erreichbar", "Dictado de Hex: servidor inaccesible", "Диктування Hex: сервер недоступний"]),
    ("Hex can't reach {}. Check that the server is on and running hex serve, then retry.", ["Hex nie może połączyć się z {}. Sprawdź, czy serwer jest włączony i uruchamia hex serve, a następnie spróbuj ponownie.", "Hex 无法连接 {}。请确认服务器已开机并正在运行 hex serve，然后重试。", "Hex が {} に接続できません。サーバーの電源が入っていて hex serve が実行中か確認してから、再試行してください。", "Hex erreicht {} nicht. Prüfe, ob der Server eingeschaltet ist und hex serve läuft, und versuche es dann erneut.", "Hex no puede conectar con {}. Comprueba que el servidor está encendido y ejecuta hex serve, y vuelve a intentarlo.", "Hex не може з'єднатися з {}. Перевірте, що сервер увімкнено й на ньому працює hex serve, а потім повторіть спробу."]),
    ("Your last dictation is held in memory until you retry. Hex never saves it to disk.", ["Ostatnie dyktowanie jest przechowywane w pamięci do ponownej próby. Hex nigdy nie zapisuje go na dysku.", "你上次的听写暂存在内存中，等待重试。Hex 绝不会将其保存到磁盘。", "最後の音声入力は再試行するまでメモリに保持されます。Hex がディスクに保存することはありません。", "Dein letztes Diktat wird bis zum erneuten Versuch im Arbeitsspeicher gehalten. Hex speichert es nie auf der Festplatte.", "Tu último dictado se guarda en memoria hasta que vuelvas a intentarlo. Hex nunca lo guarda en el disco.", "Ваше останнє диктування зберігається в пам'яті до повторної спроби. Hex ніколи не записує його на диск."]),
    ("Use local instead", ["Użyj lokalnie", "改用本机", "このデバイスで処理", "Stattdessen lokal verwenden", "Usar en local", "Використати локально"]),
    ("Use local transcription?", ["Używać transkrypcji lokalnej?", "使用本机转写？", "このデバイスで文字起こししますか？", "Lokale Transkription verwenden?", "¿Usar la transcripción local?", "Використовувати локальну транскрипцію?"]),
    ("Hex will download {model} ({size}) to this device and transcribe here instead of on your server.", ["Hex pobierze {model} ({size}) na to urządzenie i będzie transkrybować tutaj zamiast na Twoim serwerze.", "Hex 将把 {model}（{size}）下载到此设备，并在此转写，而不是在你的服务器上。", "Hex は {model}（{size}）をこのデバイスにダウンロードし、サーバーではなくここで文字起こしします。", "Hex lädt {model} ({size}) auf dieses Gerät und transkribiert hier statt auf deinem Server.", "Hex descargará {model} ({size}) en este dispositivo y transcribirá aquí en lugar de en tu servidor.", "Hex завантажить {model} ({size}) на цей пристрій і транскрибуватиме тут, а не на вашому сервері."]),
    ("{} is already on this device. Hex will transcribe here instead of on your server.", ["{} jest już na tym urządzeniu. Hex będzie transkrybować tutaj zamiast na Twoim serwerze.", "{} 已在此设备上。Hex 将在此转写，而不是在你的服务器上。", "{} はすでにこのデバイスにあります。Hex はサーバーではなくここで文字起こしします。", "{} ist bereits auf diesem Gerät. Hex transkribiert hier statt auf deinem Server.", "{} ya está en este dispositivo. Hex transcribirá aquí en lugar de en tu servidor.", "{} уже є на цьому пристрої. Hex транскрибуватиме тут, а не на вашому сервері."]),
    ("Use local", ["Użyj lokalnie", "使用本机", "このデバイスを使用", "Lokal verwenden", "Usar local", "Використати локально"]),
    ("Still unreachable. Check the server and try again.", ["Nadal nieosiągalny. Sprawdź serwer i spróbuj ponownie.", "仍然无法连接。请检查服务器后重试。", "まだ接続できません。サーバーを確認して、もう一度お試しください。", "Immer noch nicht erreichbar. Prüfe den Server und versuche es erneut.", "Sigue inaccesible. Comprueba el servidor y vuelve a intentarlo.", "Досі недоступний. Перевірте сервер і спробуйте ще раз."]),
    ("Your retried dictation is on the clipboard.", ["Ponowione dyktowanie jest w schowku.", "重试的听写已在剪贴板中。", "再試行した音声入力はクリップボードにあります。", "Dein erneut gesendetes Diktat ist in der Zwischenablage.", "Tu dictado reintentado está en el portapapeles.", "Повторене диктування в буфері обміну."]),
    ("Press {} to retry or use local instead", ["Naciśnij {}, aby ponowić lub użyć lokalnie", "按 {} 重试或改用本机", "{} を押して再試行するか、このデバイスで処理します", "Drücke {}, um es erneut zu versuchen oder lokal zu verwenden", "Pulsa {} para reintentar o usar en local", "Натисніть {}, щоб повторити або використати локально"]),
    ("Server unreachable. Your dictation is held in memory for Retry.", ["Serwer nieosiągalny. Dyktowanie jest przechowywane w pamięci do ponownej próby.", "无法连接服务器。你的听写暂存在内存中，等待重试。", "サーバーに接続できません。音声入力は再試行のためメモリに保持されています。", "Server nicht erreichbar. Dein Diktat wird für einen erneuten Versuch im Arbeitsspeicher gehalten.", "Servidor inaccesible. Tu dictado se guarda en memoria para reintentarlo.", "Сервер недоступний. Диктування зберігається в пам'яті для повторної спроби."]),
    ("On {}", ["Na {}", "在 {} 上", "{} 上", "Auf {}", "En {}", "На {}"]),
    ("Used by 1 device", ["Używany przez 1 urządzenie", "1 台设备在用", "1 台のデバイスで使用中", "Von 1 Gerät verwendet", "Lo usa 1 dispositivo", "Використовує 1 пристрій"]),
    ("Used by {} devices", ["Używany przez urządzenia: {}", "{} 台设备在用", "{} 台のデバイスで使用中", "Von {} Geräten verwendet", "Lo usan {} dispositivos", "Пристроїв, що використовують: {}"]),
    ("Models on {}", ["Modele na {}", "{} 上的模型", "{} のモデル", "Modelle auf {}", "Modelos en {}", "Моделі на {}"]),
    ("Couldn't load the server's models", ["Nie udało się wczytać modeli serwera", "无法加载服务器的模型", "サーバーのモデルを読み込めませんでした", "Die Modelle des Servers konnten nicht geladen werden", "No se pudieron cargar los modelos del servidor", "Не вдалося завантажити моделі сервера"]),
    ("Changing the model changes it for every device that uses this server.", ["Zmiana modelu zmienia go na każdym urządzeniu korzystającym z tego serwera.", "更改模型会同时更改使用此服务器的所有设备的模型。", "モデルを変更すると、このサーバーを使うすべてのデバイスで変更されます。", "Wenn du das Modell änderst, ändert es sich für jedes Gerät, das diesen Server nutzt.", "Cambiar el modelo lo cambia en todos los dispositivos que usan este servidor.", "Зміна моделі змінює її для кожного пристрою, що використовує цей сервер."]),
];

#[rustfmt::skip]
pub(super) const FRENCH: &[(&str, &str)] = &[
    ("Press {} to retry or use local instead", "Appuyez sur {} pour réessayer ou utiliser en local"),
    ("No server paired", "Aucun serveur associé"),
    ("Server unreachable", "Serveur injoignable"),
    ("Hex Dictation: server unreachable", "Dictée Hex : serveur injoignable"),
    ("Hex can't reach {}. Check that the server is on and running hex serve, then retry.", "Hex ne parvient pas à joindre {}. Vérifiez que le serveur est allumé et exécute hex serve, puis réessayez."),
    ("Your last dictation is held in memory until you retry. Hex never saves it to disk.", "Votre dernière dictée est gardée en mémoire jusqu’à ce que vous réessayiez. Hex ne l’enregistre jamais sur le disque."),
    ("Use local instead", "Utiliser en local"),
    ("Use local transcription?", "Utiliser la transcription locale ?"),
    ("Hex will download {model} ({size}) to this device and transcribe here instead of on your server.", "Hex téléchargera {model} ({size}) sur cet appareil et transcrira ici plutôt que sur votre serveur."),
    ("{} is already on this device. Hex will transcribe here instead of on your server.", "{} est déjà sur cet appareil. Hex transcrira ici plutôt que sur votre serveur."),
    ("Use local", "Utiliser en local"),
    ("Still unreachable. Check the server and try again.", "Toujours injoignable. Vérifiez le serveur et réessayez."),
    ("Your retried dictation is on the clipboard.", "Votre dictée renvoyée est dans le presse-papiers."),
    ("Server unreachable. Your dictation is held in memory for Retry.", "Serveur injoignable. Votre dictée est gardée en mémoire pour Réessayer."),
    ("On {}", "Sur {}"),
    ("Used by 1 device", "Utilisé par 1 appareil"),
    ("Used by {} devices", "Utilisé par {} appareils"),
    ("Models on {}", "Modèles sur {}"),
    ("Couldn't load the server's models", "Impossible de charger les modèles du serveur"),
    ("Changing the model changes it for every device that uses this server.", "Changer de modèle le change pour chaque appareil qui utilise ce serveur."),
];

#[rustfmt::skip]
pub(super) const PORTUGUESE: &[(&str, &str)] = &[
    ("Press {} to retry or use local instead", "Pressione {} para tentar novamente ou usar localmente"),
    ("No server paired", "Nenhum servidor emparelhado"),
    ("Server unreachable", "Servidor inacessível"),
    ("Hex Dictation: server unreachable", "Ditado do Hex: servidor inacessível"),
    ("Hex can't reach {}. Check that the server is on and running hex serve, then retry.", "O Hex não consegue acessar {}. Verifique se o servidor está ligado e executando hex serve e tente novamente."),
    ("Your last dictation is held in memory until you retry. Hex never saves it to disk.", "Seu último ditado fica na memória até você tentar novamente. O Hex nunca o salva no disco."),
    ("Use local instead", "Usar localmente"),
    ("Use local transcription?", "Usar transcrição local?"),
    ("Hex will download {model} ({size}) to this device and transcribe here instead of on your server.", "O Hex vai baixar {model} ({size}) para este dispositivo e transcrever aqui em vez de no seu servidor."),
    ("{} is already on this device. Hex will transcribe here instead of on your server.", "{} já está neste dispositivo. O Hex vai transcrever aqui em vez de no seu servidor."),
    ("Use local", "Usar local"),
    ("Still unreachable. Check the server and try again.", "Ainda inacessível. Verifique o servidor e tente novamente."),
    ("Your retried dictation is on the clipboard.", "Seu ditado reenviado está na área de transferência."),
    ("Server unreachable. Your dictation is held in memory for Retry.", "Servidor inacessível. Seu ditado fica na memória para tentar novamente."),
    ("On {}", "Em {}"),
    ("Used by 1 device", "Usado por 1 dispositivo"),
    ("Used by {} devices", "Usado por {} dispositivos"),
    ("Models on {}", "Modelos em {}"),
    ("Couldn't load the server's models", "Não foi possível carregar os modelos do servidor"),
    ("Changing the model changes it for every device that uses this server.", "Trocar o modelo troca-o em todos os dispositivos que usam este servidor."),
];

#[rustfmt::skip]
pub(super) const RUSSIAN: &[(&str, &str)] = &[
    ("Press {} to retry or use local instead", "Нажмите {}, чтобы повторить или использовать локально"),
    ("No server paired", "Нет сопряжённого сервера"),
    ("Server unreachable", "Сервер недоступен"),
    ("Hex Dictation: server unreachable", "Диктовка Hex: сервер недоступен"),
    ("Hex can't reach {}. Check that the server is on and running hex serve, then retry.", "Hex не может связаться с {}. Убедитесь, что сервер включён и на нём запущен hex serve, затем повторите."),
    ("Your last dictation is held in memory until you retry. Hex never saves it to disk.", "Последняя диктовка хранится в памяти до повторной попытки. Hex никогда не сохраняет её на диск."),
    ("Use local instead", "Использовать локально"),
    ("Use local transcription?", "Использовать локальную транскрипцию?"),
    ("Hex will download {model} ({size}) to this device and transcribe here instead of on your server.", "Hex загрузит {model} ({size}) на это устройство и будет транскрибировать здесь, а не на вашем сервере."),
    ("{} is already on this device. Hex will transcribe here instead of on your server.", "{} уже есть на этом устройстве. Hex будет транскрибировать здесь, а не на вашем сервере."),
    ("Use local", "Использовать локально"),
    ("Still unreachable. Check the server and try again.", "Всё ещё недоступен. Проверьте сервер и попробуйте снова."),
    ("Your retried dictation is on the clipboard.", "Повторённая диктовка в буфере обмена."),
    ("Server unreachable. Your dictation is held in memory for Retry.", "Сервер недоступен. Диктовка хранится в памяти для повторной попытки."),
    ("On {}", "На {}"),
    ("Used by 1 device", "Использует 1 устройство"),
    ("Used by {} devices", "Устройств, использующих модель: {}"),
    ("Models on {}", "Модели на {}"),
    ("Couldn't load the server's models", "Не удалось загрузить модели сервера"),
    ("Changing the model changes it for every device that uses this server.", "Смена модели меняет её для каждого устройства, использующего этот сервер."),
];

#[rustfmt::skip]
pub(super) const HUNGARIAN: &[(&str, &str)] = &[
    ("Press {} to retry or use local instead", "Nyomd meg: {}, az újrapróbáláshoz vagy a helyi használathoz"),
    ("No server paired", "Nincs párosított szerver"),
    ("Server unreachable", "A szerver nem érhető el"),
    ("Hex Dictation: server unreachable", "Hex diktálás: a szerver nem érhető el"),
    ("Hex can't reach {}. Check that the server is on and running hex serve, then retry.", "A Hex nem éri el ezt: {}. Ellenőrizd, hogy a szerver be van-e kapcsolva és fut-e rajta a hex serve, majd próbáld újra."),
    ("Your last dictation is held in memory until you retry. Hex never saves it to disk.", "Az utolsó diktálásod az újrapróbálásig a memóriában marad. A Hex soha nem menti lemezre."),
    ("Use local instead", "Inkább helyben"),
    ("Use local transcription?", "Helyi átírást használsz?"),
    ("Hex will download {model} ({size}) to this device and transcribe here instead of on your server.", "A Hex letölti a(z) {model} modellt ({size}) erre az eszközre, és itt ír át a szervered helyett."),
    ("{} is already on this device. Hex will transcribe here instead of on your server.", "A(z) {} már ezen az eszközön van. A Hex itt ír át a szervered helyett."),
    ("Use local", "Helyi használata"),
    ("Still unreachable. Check the server and try again.", "Még mindig nem érhető el. Ellenőrizd a szervert, és próbáld újra."),
    ("Your retried dictation is on the clipboard.", "Az újraküldött diktálás a vágólapon van."),
    ("Server unreachable. Your dictation is held in memory for Retry.", "A szerver nem érhető el. A diktálásod a memóriában marad az újrapróbáláshoz."),
    ("On {}", "Itt: {}"),
    ("Used by 1 device", "1 eszköz használja"),
    ("Used by {} devices", "{} eszköz használja"),
    ("Models on {}", "Modellek itt: {}"),
    ("Couldn't load the server's models", "Nem sikerült betölteni a szerver modelljeit"),
    ("Changing the model changes it for every device that uses this server.", "A modell módosítása minden olyan eszközön módosítja, amely ezt a szervert használja."),
];

#[rustfmt::skip]
pub(super) const TURKISH: &[(&str, &str)] = &[
    ("Press {} to retry or use local instead", "Yeniden denemek veya yerel kullanmak için {} tuşuna basın"),
    ("No server paired", "Eşleştirilmiş sunucu yok"),
    ("Server unreachable", "Sunucuya ulaşılamıyor"),
    ("Hex Dictation: server unreachable", "Hex Dikte: sunucuya ulaşılamıyor"),
    ("Hex can't reach {}. Check that the server is on and running hex serve, then retry.", "Hex, {} sunucusuna ulaşamıyor. Sunucunun açık olduğunu ve hex serve çalıştırdığını kontrol edip yeniden deneyin."),
    ("Your last dictation is held in memory until you retry. Hex never saves it to disk.", "Son dikteniz yeniden deneyene kadar bellekte tutulur. Hex onu asla diske kaydetmez."),
    ("Use local instead", "Bunun yerine yerel kullan"),
    ("Use local transcription?", "Yerel yazıya dökme kullanılsın mı?"),
    ("Hex will download {model} ({size}) to this device and transcribe here instead of on your server.", "Hex, {model} modelini ({size}) bu cihaza indirecek ve sunucunuz yerine burada yazıya dökecek."),
    ("{} is already on this device. Hex will transcribe here instead of on your server.", "{} zaten bu cihazda. Hex, sunucunuz yerine burada yazıya dökecek."),
    ("Use local", "Yerel kullan"),
    ("Still unreachable. Check the server and try again.", "Hâlâ ulaşılamıyor. Sunucuyu kontrol edip yeniden deneyin."),
    ("Your retried dictation is on the clipboard.", "Yeniden denenen dikteniz panoda."),
    ("Server unreachable. Your dictation is held in memory for Retry.", "Sunucuya ulaşılamıyor. Dikteniz yeniden denemek için bellekte tutuluyor."),
    ("On {}", "{} üzerinde"),
    ("Used by 1 device", "1 cihaz kullanıyor"),
    ("Used by {} devices", "{} cihaz kullanıyor"),
    ("Models on {}", "{} üzerindeki modeller"),
    ("Couldn't load the server's models", "Sunucunun modelleri yüklenemedi"),
    ("Changing the model changes it for every device that uses this server.", "Modeli değiştirmek, bu sunucuyu kullanan her cihaz için değiştirir."),
];
