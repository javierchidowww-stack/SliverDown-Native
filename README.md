# SliverDown Native v1.3.0

Reproductor y descargador de música para Windows escrito en **Rust + egui** (eframe/glow).
Sin Electron, sin WebView, sin Node y sin ffmpeg: la descarga usa `yt-dlp.exe`, y la
conversión a MP3 (decodificar + LAME + etiquetas ID3/portada) y la reproducción se hacen
en Rust puro.

> **Aviso:** proyecto para uso personal y educativo, sin afiliación con YouTube/Google.
> Respeta los derechos de autor y los términos de servicio de las plataformas; no descargues
> ni redistribuyas contenido que no tengas derecho a usar. Ver [Aviso legal](#aviso-legal).

## Estructura

```
Cargo.toml                dependencias y perfil release
Cargo.lock                versiones exactas compiladas (v1.3.0)
LICENSE                   licencia MIT del código
assets/icon.png           icono de la app (lo incrusta main.rs)
assets/SliverDown.ico     icono para accesos directos e instalador
scripts/icon.py           genera assets/icon.png (Python puro, sin dependencias)
scripts/instalador.nsi    script del instalador (NSIS 3)
src/main.rs               arranque, workers de descarga, chequeo diario de yt-dlp, fuentes/icono
src/audio.rs              motor de reproducción (rodio + fuente Symphonia propia con seek limpio)
src/app.rs                interfaz completa en egui + estado de la app
src/backend/mod.rs        módulos del backend
src/backend/events.rs     eventos del hilo de fondo hacia la UI
src/backend/state.rs      AppState y rutas de datos
src/backend/util.rs       JSON atómico, config, índice, playlists
src/backend/tools.rs      yt-dlp: búsqueda, resolver enlaces, descarga, cancelar, actualizar
src/backend/media.rs      Symphonia (decodificar/duración), LAME (MP3), id3 (etiquetas/portada)
src/backend/library.rs    biblioteca: listar, importar MP3, favoritos, play count, borrar
src/backend/playlists.rs  playlists: CRUD, añadir/quitar, importar/exportar M3U
src/backend/lyrics.rs     letras vía lrclib.net (sincronizadas o planas)
```

## Compilar

Requisitos (solo para desarrollar/compilar; la app ya compilada no los necesita):

- Rust estable con host **GNU** (`x86_64-pc-windows-gnu`). La v1.3.0 se compiló con Rust 1.101.0:
  `rustup default stable-x86_64-pc-windows-gnu` (perfil `minimal` basta).
- `w64devkit` (gcc/ld/binutils) en el `PATH`; lo necesita `mp3lame-encoder` para compilar LAME.
- `LIBRARY_PATH` apuntando a las librerías `self-contained` del toolchain GNU.
- El `curl.exe` que ya trae Windows 10/11 (lo usa la app en tiempo de ejecución para portadas, letras y actualizar yt-dlp).

En PowerShell (ajusta las rutas):

```powershell
$env:PATH = "C:\ruta\w64devkit\bin;$env:PATH"
$env:LIBRARY_PATH = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"
cargo build --release
```

El binario queda en `target\release\sliverdown.exe`. Para usarlo, cópialo como
`SliverDown.exe` en la carpeta de la app, junto a `yt-dlp.exe` y `LEEME.txt`.

El icono se regenera con `python scripts/icon.py` (escribe `assets/icon.png`).

### Instalador (NSIS)

El instalador de la v1.3.0 se armó con NSIS 3.13. Copia `SliverDown.exe`, `yt-dlp.exe`,
`LEEME.txt` y `assets/SliverDown.ico` a una carpeta junto a `scripts/instalador.nsi` y ejecuta
`makensis.exe instalador.nsi`. Instala por usuario (sin admin) en `%LOCALAPPDATA%\Programs\SliverDown`,
crea accesos directos en el Escritorio y el Menú Inicio, registra el desinstalador en
"Agregar o quitar programas" y no toca `%APPDATA%\SliverDown` al desinstalar.

## Datos del usuario

Todo se guarda en `%APPDATA%\SliverDown` (se puede cambiar con la variable `SLIVERDOWN_DATA_DIR`):

- `music\` — biblioteca por defecto: MP3s con nombre `Titulo [id].mp3` + `index.json` (título, artista, duración, favorito, playCount, lastPlayed).
- `playlists.json` — playlists.
- `config.json` — tema, volumen, velocidad y carpeta de descargas personalizada.
- `cookies.txt` — opcional, para videos con restricción de edad.
- `bin\yt-dlp.exe` — copia auto-actualizada de yt-dlp (se comprueba una vez al día).

Orden de búsqueda de `yt-dlp.exe`: `%APPDATA%\SliverDown\bin\yt-dlp.exe` → carpeta del exe → `PATH`.
La variable `SLIVERDOWN_BIN_DIR` fuerza la carpeta del binario.

## Funciones

- **Buscar**: YouTube (20 resultados) y YouTube Music (12 canciones), o pegar un enlace de video/playlist (hasta 200 temas) con botón «Descargar todo».
- **Descargas**: cola con 2 workers en paralelo, progreso/velocidad, cancelar, reintentar; `yt-dlp` baja el mejor audio y SliverDown lo convierte a MP3 (VBR máxima o CBR 320/256/192/128 kbps), con etiquetas ID3v2.4 y portada incrustada.
- **Biblioteca**: reproducir, filtrar, ordenar (recientes, título, artista, más escuchadas), favoritas, agrupar por artista, importar MP3, borrar.
- **Playlists**: crear, renombrar, eliminar, añadir/quitar canciones, reordenar con Subir/Bajar, importar y exportar `.m3u`/`.m3u8`.
- **Reproductor**: cola, aleatorio, repetir, velocidad 0.75×–2×, volumen, barra de progreso, auto-avance, temporizador (minutos o al terminar la canción), mini reproductor siempre encima (430×168 ↔ 1180×780).
- **Letras**: búsqueda en lrclib.net, resaltado de la línea actual y clic para saltar a ese punto.
- **Extras**: tema claro/oscuro persistente, ajustes, actualización automática de yt-dlp, cookies de YouTube.
- **Atajos**: `Espacio` play/pausa · `←/→` ±5 s · `Ctrl+←/→` anterior/siguiente · `↑/↓` volumen · `M` silenciar · `Ctrl+F` buscar · `Ctrl+1/2/3` Buscar/Biblioteca/Playlists · `Ctrl+L` letra · `Ctrl+J` descargas · `Ctrl+M` mini · `Esc` cerrar.

## Limitaciones conocidas

- Sin bandeja del sistema, sin teclas multimedia/SMTC y sin notificaciones nativas de Windows.
- Solo exporta MP3; ni el instalador ni el `.exe` están firmados (Windows SmartScreen puede avisar la primera vez).
- Necesita OpenGL (backend `glow` de eframe).

## Aviso legal

SliverDown es una herramienta **para uso personal y educativo**. No está afiliada, patrocinada
ni respaldada por YouTube, Google ni YouTube Music.

- Respeta los **derechos de autor** y los **términos de servicio** de las plataformas que uses.
  No descargues contenido que no tengas derecho a descargar ni lo redistribuyas.
- La descarga la realiza `yt-dlp` (proyecto independiente, de dominio público); SliverDown solo
  lo invoca. Las letras se consultan en lrclib.net.
- Los autores no se hacen responsables del uso que se le dé a la aplicación ni de las
  consecuencias legales derivadas de descargar o compartir contenido protegido.
- Si eres titular de derechos y crees que algo de este repositorio te afecta, abre un issue
  y se atenderá.

## Licencia

El código de SliverDown se publica bajo la licencia **MIT** (ver [`LICENSE`](LICENSE)).

Dependencias de terceros (cada una con su propia licencia): egui/eframe (MIT/Apache-2.0),
rodio (MIT/Apache-2.0), symphonia (MPL-2.0), mp3lame-encoder + LAME (LGPL-2.0),
id3 (MIT), image (MIT/Apache-2.0), rfd (MIT), open (MIT), serde_json (MIT/Apache-2.0),
url (MIT/Apache-2.0) y `yt-dlp` (Unlicense).
