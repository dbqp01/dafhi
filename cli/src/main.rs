//! `ciacco` — operate the running Ciacco app from a shell or an agent.
//!
//! Talks HTTP to the app's loopback agent API; never opens the database, so
//! there is a single writer (the app) and playback state stays in one place.

mod api;
mod mcp;

use std::io::IsTerminal;
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use serde_json::{json, Value};

use api::{Agent, CliError};

#[derive(Parser)]
#[command(
    name = "ciacco",
    version,
    about = "Opera Ciacco (reproductor de música) desde la terminal",
    long_about = "CLI delgada sobre la API loopback de Ciacco. Si la app no está corriendo, \
                  la lanza oculta en la bandeja (--tray). Usá --json para agentes."
)]
struct Cli {
    /// Salida JSON para agentes/scripts
    #[arg(long, global = true)]
    json: bool,
    /// Ruta alternativa a agent.json
    #[arg(long, global = true, value_name = "PATH")]
    agent: Option<PathBuf>,
    /// No lanzar la app si no está corriendo
    #[arg(long, global = true)]
    no_launch: bool,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Estado de la app: versión, biblioteca, reproducción y trabajos
    Status,
    /// Biblioteca: búsqueda, detalle, playlists e indexado
    Library {
        #[command(subcommand)]
        command: LibraryCommand,
    },
    /// Reproducir una pista por id
    Play {
        track_id: i64,
        /// Posición inicial en segundos
        #[arg(long)]
        position: Option<f64>,
    },
    /// Control de reproducción
    Control {
        #[command(subcommand)]
        command: ControlCommand,
    },
    /// Letras: leer, escribir o exportar LRC
    Lyrics {
        #[command(subcommand)]
        command: LyricsCommand,
    },
    /// Alinear la letra de una pista (motor local, Windows)
    Align {
        track_id: i64,
        /// local (Windows) — remote llega con la fase de cómputo remoto
        #[arg(long, default_value = "local")]
        engine: String,
        /// LRC de referencia para alinear en vez de la letra guardada
        #[arg(long, value_name = "FILE")]
        text: Option<PathBuf>,
        /// Encolar y salir sin esperar el resultado
        #[arg(long)]
        no_wait: bool,
    },
    /// Analizar ánimo/BPM/tonalidad (SoundEvaluate)
    Analyze {
        /// Pista concreta
        #[arg(conflicts_with = "library")]
        track_id: Option<i64>,
        /// Toda la biblioteca pendiente
        #[arg(long)]
        library: bool,
        /// Tope de pistas al analizar la biblioteca
        #[arg(long)]
        limit: Option<u32>,
        /// Ignorar el caché y recalcular
        #[arg(long)]
        force: bool,
        /// Encolar y salir sin esperar
        #[arg(long)]
        no_wait: bool,
    },
    /// Pistas parecidas a una pista (features + metadata + uso)
    Similar {
        track_id: i64,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Playlists propias
    Playlist {
        #[command(subcommand)]
        command: PlaylistCommand,
    },
    /// Trabajos en segundo plano
    Jobs {
        #[command(subcommand)]
        command: JobsCommand,
    },
    /// Compute peers (fase remota)
    Compute {
        #[command(subcommand)]
        command: ComputeCommand,
    },
    /// Servidor MCP por stdio (para Claude, Cursor, etc.)
    Mcp,
}

#[derive(Subcommand)]
enum LibraryCommand {
    /// Buscar pistas por título, artista, álbum o género
    Search {
        query: String,
        #[arg(long, default_value_t = 30)]
        limit: usize,
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },
    /// Detalle completo de una pista
    Track { track_id: i64 },
    /// Listar playlists escaneadas y propias
    Playlists,
    /// Reindexar la biblioteca
    Index {
        #[arg(long)]
        no_wait: bool,
    },
}

#[derive(Subcommand)]
enum ControlCommand {
    Pause,
    Resume,
    Stop,
    Toggle,
    Next,
    Previous,
    /// Saltar a un segundo
    Seek {
        seconds: f64,
    },
    /// Volumen en porcentaje (0-100)
    Volume {
        percent: u8,
    },
}

#[derive(Subcommand)]
enum LyricsCommand {
    /// Leer la letra actual
    Get {
        track_id: i64,
        /// Permitir buscar en LRCLIB
        #[arg(long)]
        online: bool,
    },
    /// Escribir un LRC válido (422 si no tiene timestamps)
    Set {
        track_id: i64,
        #[arg(long, value_name = "FILE")]
        file: PathBuf,
        /// Pisar un .lrc existente (deja .bak)
        #[arg(long)]
        overwrite: bool,
    },
    /// Exportar la letra a un archivo LRC
    Export {
        track_id: i64,
        #[arg(long, value_name = "FILE")]
        out: PathBuf,
        #[arg(long)]
        online: bool,
    },
}

#[derive(Subcommand)]
enum PlaylistCommand {
    /// Crear una playlist con ids de pista
    Create {
        name: String,
        #[arg(long, required = true, value_delimiter = ',')]
        tracks: Vec<i64>,
    },
    /// Renombrar y/o reemplazar las pistas de una playlist
    Update {
        name: String,
        #[arg(long)]
        new_name: Option<String>,
        #[arg(long, value_delimiter = ',')]
        tracks: Option<Vec<i64>>,
    },
    /// Listar playlists propias
    List,
}

#[derive(Subcommand)]
enum JobsCommand {
    /// Estado de un trabajo
    Get { job_id: String },
    /// Cancelar un trabajo
    Cancel { job_id: String },
}

#[derive(Subcommand)]
enum ComputeCommand {
    /// Peers de cómputo emparejados
    Peers,
    /// Emparejar un peer con el string ciacco-pair://
    Pair { pairing: String },
}

fn main() {
    let cli = Cli::parse();
    if let Err(err) = run(cli) {
        eprintln!("error: {err}");
        std::process::exit(err.exit_code());
    }
}

fn run(cli: Cli) -> Result<(), CliError> {
    let agent = Agent::connect(cli.agent.as_deref(), !cli.no_launch)?;
    let json = cli.json;
    match cli.command {
        Commands::Mcp => mcp::serve(agent),
        Commands::Status => {
            let status = agent.get("/v1/status")?;
            if json {
                return print_json(&status);
            }
            print_status(&status);
            Ok(())
        }
        Commands::Library { command } => library(&agent, command, json),
        Commands::Play { track_id, position } => {
            let body = json!({
                "trackId": track_id,
                "positionMs": position.map(|seconds| (seconds * 1000.0).round() as u64),
            });
            let state = agent.post("/v1/playback/play", body)?;
            if json {
                return print_json(&state);
            }
            print_playback(&state);
            Ok(())
        }
        Commands::Control { command } => control(&agent, command, json),
        Commands::Lyrics { command } => lyrics(&agent, command, json),
        Commands::Align {
            track_id,
            engine,
            text,
            no_wait,
        } => {
            let reference = match text {
                Some(path) => Some(read_file(&path)?),
                None => None,
            };
            let body = json!({ "engine": engine, "text": reference });
            let started = agent.post(&format!("/v1/lyrics/{track_id}/align"), body)?;
            let job_id = job_id_of(&started)?;
            if no_wait {
                return print_json(&started);
            }
            let job = wait_with_progress(&agent, &job_id, json)?;
            if json {
                return print_json(&job);
            }
            println!(
                "Alineación terminada: {}",
                job["message"].as_str().unwrap_or("ok")
            );
            Ok(())
        }
        Commands::Analyze {
            track_id,
            library,
            limit,
            force,
            no_wait,
        } => analyze(&agent, track_id, library, limit, force, no_wait, json),
        Commands::Similar { track_id, limit } => {
            let similar = agent.get(&format!(
                "/v1/library/tracks/{track_id}/similar?limit={limit}"
            ))?;
            if json {
                return print_json(&similar);
            }
            let items = similar.as_array().cloned().unwrap_or_default();
            println!("{} pistas parecidas a #{}", items.len(), track_id);
            for item in items {
                let score = item["score"].as_f64().unwrap_or(0.0);
                println!("{:>5.0}%  {}", score * 100.0, track_line(&item["track"]));
            }
            Ok(())
        }
        Commands::Playlist { command } => playlist(&agent, command, json),
        Commands::Jobs { command } => jobs(&agent, command, json),
        Commands::Compute { command } => compute(&agent, command, json),
    }
}

fn library(agent: &Agent, command: LibraryCommand, json: bool) -> Result<(), CliError> {
    match command {
        LibraryCommand::Search {
            query,
            limit,
            offset,
        } => {
            let page = agent.get(&format!(
                "/v1/library/tracks?search={}&limit={limit}&offset={offset}",
                api::encode(&query)
            ))?;
            if json {
                return print_json(&page);
            }
            let tracks = page["tracks"].as_array().cloned().unwrap_or_default();
            let total = page["total"].as_u64().unwrap_or(0);
            println!(
                "{} resultado(s) de \"{}\" (mostrando {})",
                total,
                query,
                tracks.len()
            );
            for track in tracks {
                println!("{}", track_line(&track));
            }
            Ok(())
        }
        LibraryCommand::Track { track_id } => {
            let track = agent.get(&format!("/v1/library/tracks/{track_id}"))?;
            if json {
                return print_json(&track);
            }
            println!("{}", bold(&track_line(&track)));
            println!("path  {}", track["path"].as_str().unwrap_or(""));
            println!(
                "género {} · año {} · pistas {} · BPM {}",
                value_or(&track["genre"], "—"),
                value_or(&track["year"], "—"),
                value_or(&track["trackNumber"], "—"),
                value_or(&track["beatsPerMinute"], "—"),
            );
            println!(
                "reproducciones {} · saltos {} · rating {} · favorita {}",
                value_or(&track["playCount"], "0"),
                value_or(&track["skipCount"], "0"),
                value_or(&track["rating"], "—"),
                value_or(&track["love"], "no"),
            );
            Ok(())
        }
        LibraryCommand::Playlists => {
            let body = agent.get("/v1/library/playlists")?;
            if json {
                return print_json(&body);
            }
            let custom = body["custom"].as_array().cloned().unwrap_or_default();
            let scanned = body["playlists"].as_array().cloned().unwrap_or_default();
            println!("Playlists propias ({})", custom.len());
            for item in custom {
                println!(
                    "  {}  ({} pistas)",
                    item["name"].as_str().unwrap_or("?"),
                    item["trackPaths"].as_array().map(Vec::len).unwrap_or(0)
                );
            }
            println!("Playlists escaneadas ({})", scanned.len());
            for item in scanned {
                println!(
                    "  {}  ({} pistas)",
                    item["name"].as_str().unwrap_or("?"),
                    item["trackCount"].as_u64().unwrap_or(0)
                );
            }
            Ok(())
        }
        LibraryCommand::Index { no_wait } => {
            let started = agent.post_empty("/v1/library/index")?;
            let job_id = job_id_of(&started)?;
            if no_wait {
                return print_json(&started);
            }
            let job = wait_with_progress(agent, &job_id, json)?;
            if json {
                return print_json(&job);
            }
            println!(
                "Biblioteca indexada: {}",
                job["message"].as_str().unwrap_or("ok")
            );
            Ok(())
        }
    }
}

fn control(agent: &Agent, command: ControlCommand, json: bool) -> Result<(), CliError> {
    let (action, body) = match command {
        ControlCommand::Pause => ("pause", json!({})),
        ControlCommand::Resume => ("resume", json!({})),
        ControlCommand::Stop => ("stop", json!({})),
        ControlCommand::Toggle => ("toggle", json!({})),
        ControlCommand::Next => ("next", json!({})),
        ControlCommand::Previous => ("previous", json!({})),
        ControlCommand::Seek { seconds } => (
            "seek",
            json!({ "positionMs": (seconds.max(0.0) * 1000.0).round() as u64 }),
        ),
        ControlCommand::Volume { percent } => (
            "volume",
            json!({ "volume": percent.min(100) as f32 / 100.0 }),
        ),
    };
    let result = agent.post(&format!("/v1/playback/{action}"), body)?;
    if json {
        return print_json(&result);
    }
    if result["accepted"].as_bool() == Some(true) {
        println!("enviado: {action}");
    } else {
        print_playback(&result);
    }
    Ok(())
}

fn lyrics(agent: &Agent, command: LyricsCommand, json: bool) -> Result<(), CliError> {
    match command {
        LyricsCommand::Get { track_id, online } => {
            let query = if online { "?online=1" } else { "" };
            let lyrics = agent.get(&format!("/v1/lyrics/{track_id}{query}"))?;
            if json {
                return print_json(&lyrics);
            }
            print_lyrics_summary(&lyrics);
            if let Some(text) = lyrics["text"].as_str() {
                println!();
                println!("{text}");
            }
            Ok(())
        }
        LyricsCommand::Set {
            track_id,
            file,
            overwrite,
        } => {
            let lrc = read_file(&file)?;
            let result = agent.post(
                &format!("/v1/lyrics/{track_id}"),
                json!({ "lrc": lrc, "overwrite": overwrite }),
            )?;
            if json {
                return print_json(&result);
            }
            println!(
                "Letra de #{} guardada en {}",
                track_id,
                match result["saved"].as_str() {
                    Some("sidecar") => "el archivo .lrc junto a la pista",
                    _ => "el almacén privado de la app",
                }
            );
            Ok(())
        }
        LyricsCommand::Export {
            track_id,
            out,
            online,
        } => {
            let query = if online { "?online=1" } else { "" };
            let lyrics = agent.get(&format!("/v1/lyrics/{track_id}{query}"))?;
            if json {
                print_json(&lyrics)?;
            }
            let lrc = lrc_from_lines(&lyrics);
            std::fs::write(&out, lrc).map_err(|err| {
                CliError::Other(format!("No pude escribir {}: {err}", out.display()))
            })?;
            if !json {
                println!("Letra exportada a {}", out.display());
            }
            Ok(())
        }
    }
}

fn analyze(
    agent: &Agent,
    track_id: Option<i64>,
    library: bool,
    limit: Option<u32>,
    force: bool,
    no_wait: bool,
    json: bool,
) -> Result<(), CliError> {
    if track_id.is_none() && !library {
        return Err(CliError::Usage(
            "indicá una pista (`ciacco analyze 123`) o `--library`".into(),
        ));
    }
    let body = match track_id {
        Some(id) => json!({ "trackIds": [id], "force": force }),
        None => json!({ "limit": limit, "force": force }),
    };
    let started = agent.post("/v1/analysis", body)?;
    let job_id = job_id_of(&started)?;
    if no_wait {
        return print_json(&started);
    }
    let job = wait_with_progress(agent, &job_id, json)?;
    match track_id {
        Some(id) => {
            let analysis = agent.get(&format!("/v1/analysis/{id}"))?;
            if json {
                print_json(&analysis)
            } else {
                print_analysis(&analysis);
                Ok(())
            }
        }
        None => {
            if json {
                return print_json(&job);
            }
            println!(
                "{}",
                job["message"].as_str().unwrap_or("Análisis terminado")
            );
            Ok(())
        }
    }
}

fn playlist(agent: &Agent, command: PlaylistCommand, json: bool) -> Result<(), CliError> {
    match command {
        PlaylistCommand::Create { name, tracks } => {
            let created = agent.post(
                "/v1/library/playlists",
                json!({ "name": name, "trackIds": tracks }),
            )?;
            if json {
                return print_json(&created);
            }
            println!(
                "Playlist \"{}\" creada con {} pista(s)",
                created["name"].as_str().unwrap_or(&name),
                created["trackPaths"].as_array().map(Vec::len).unwrap_or(0)
            );
            Ok(())
        }
        PlaylistCommand::Update {
            name,
            new_name,
            tracks,
        } => {
            let updated = agent.post(
                "/v1/library/playlists/update",
                json!({ "name": name, "newName": new_name, "trackIds": tracks }),
            )?;
            if json {
                return print_json(&updated);
            }
            println!(
                "Playlist \"{}\" actualizada ({} pistas)",
                updated["name"].as_str().unwrap_or(&name),
                updated["trackPaths"].as_array().map(Vec::len).unwrap_or(0)
            );
            Ok(())
        }
        PlaylistCommand::List => {
            let body = agent.get("/v1/library/playlists")?;
            if json {
                return print_json(&body);
            }
            let items = body["custom"].as_array().cloned().unwrap_or_default();
            if items.is_empty() {
                println!("0 playlists propias");
            }
            for item in items {
                println!(
                    "{}  ({} pistas)",
                    item["name"].as_str().unwrap_or("?"),
                    item["trackPaths"].as_array().map(Vec::len).unwrap_or(0)
                );
            }
            Ok(())
        }
    }
}

fn jobs(agent: &Agent, command: JobsCommand, json: bool) -> Result<(), CliError> {
    match command {
        JobsCommand::Get { job_id } => {
            let job = agent.get(&format!("/v1/jobs/{job_id}"))?;
            if json {
                return print_json(&job);
            }
            println!(
                "{}  {}  {}  {:.0}%  {}",
                job["id"].as_str().unwrap_or(&job_id),
                job["kind"].as_str().unwrap_or("?"),
                job["state"].as_str().unwrap_or("?"),
                job["progress"].as_f64().unwrap_or(0.0) * 100.0,
                job["message"].as_str().unwrap_or("")
            );
            if let Some(error) = job["error"].as_str() {
                println!("error: {error}");
            }
            Ok(())
        }
        JobsCommand::Cancel { job_id } => {
            let result = agent.post_empty(&format!("/v1/jobs/{job_id}/cancel"))?;
            if json {
                return print_json(&result);
            }
            println!("Trabajo {job_id} cancelado");
            Ok(())
        }
    }
}

fn compute(agent: &Agent, command: ComputeCommand, json: bool) -> Result<(), CliError> {
    match command {
        ComputeCommand::Peers => {
            let peers = agent.get("/v1/compute/peers")?;
            if json {
                return print_json(&peers);
            }
            let items = peers.as_array().cloned().unwrap_or_default();
            if items.is_empty() {
                println!("Sin peers de cómputo emparejados");
            }
            for peer in items {
                println!(
                    "{}  {}",
                    peer["name"].as_str().unwrap_or("peer"),
                    peer["url"].as_str().unwrap_or("")
                );
            }
            Ok(())
        }
        ComputeCommand::Pair { pairing } => {
            let result = agent.post("/v1/compute/pair", json!({ "pairing": pairing }))?;
            if json {
                return print_json(&result);
            }
            println!("{result}");
            Ok(())
        }
    }
}

// --- output helpers ---

fn print_json(value: &Value) -> Result<(), CliError> {
    println!(
        "{}",
        serde_json::to_string_pretty(value).map_err(|err| CliError::Other(err.to_string()))?
    );
    Ok(())
}

fn stdout_tty() -> bool {
    std::io::stdout().is_terminal()
}

fn styled(code: &str, text: &str) -> String {
    if stdout_tty() {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

fn bold(text: &str) -> String {
    styled("1", text)
}

fn dim(text: &str) -> String {
    styled("2", text)
}

fn green(text: &str) -> String {
    styled("32", text)
}

fn print_status(status: &Value) {
    println!(
        "{} {}  {}",
        bold("Ciacco"),
        status["appVersion"].as_str().unwrap_or(""),
        dim(&format!(
            "API v{} · pid {}",
            status["apiVersion"].as_u64().unwrap_or(0),
            status["pid"].as_u64().unwrap_or(0)
        ))
    );
    println!(
        "Biblioteca: {} pistas · {} playlists",
        value_or(&status["library"]["tracks"], "0"),
        value_or(&status["library"]["playlists"], "0")
    );
    let playback = &status["playback"];
    if let Some(title) = playback["title"].as_str() {
        let icon = if playback["isPlaying"].as_bool().unwrap_or(false)
            && !playback["isPaused"].as_bool().unwrap_or(false)
        {
            "▶"
        } else {
            "⏸"
        };
        println!(
            "Reproducción: {} {} — {}  {}",
            icon,
            bold(title),
            playback["artist"].as_str().unwrap_or(""),
            fmt_duration(playback["positionMs"].as_u64().unwrap_or(0))
        );
    } else {
        println!("Reproducción: detenido");
    }
    let jobs = status["jobs"].as_array().cloned().unwrap_or_default();
    let active: Vec<_> = jobs
        .iter()
        .filter(|job| !matches!(job["state"].as_str(), Some("done" | "failed" | "cancelled")))
        .collect();
    if !active.is_empty() {
        println!("Trabajos activos: {}", active.len());
        for job in active {
            println!(
                "  {} {} {:.0}% {}",
                job["id"].as_str().unwrap_or(""),
                job["kind"].as_str().unwrap_or(""),
                job["progress"].as_f64().unwrap_or(0.0) * 100.0,
                job["message"].as_str().unwrap_or("")
            );
        }
    }
}

fn print_playback(state: &Value) {
    match state["currentTrack"]["title"].as_str() {
        Some(title) => println!(
            "{} {} — {}  {}/{}",
            if state["isPlaying"].as_bool().unwrap_or(false)
                && !state["isPaused"].as_bool().unwrap_or(false)
            {
                "▶"
            } else {
                "⏸"
            },
            bold(title),
            state["currentTrack"]["artists"]
                .as_array()
                .map(|artists| artists
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "))
                .unwrap_or_default(),
            fmt_duration(state["positionMs"].as_u64().unwrap_or(0)),
            fmt_duration(state["durationMs"].as_u64().unwrap_or(0))
        ),
        None => println!("detenido"),
    }
}

fn print_lyrics_summary(lyrics: &Value) {
    println!(
        "Fuente: {} · {} · {} líneas{}",
        lyrics["source"].as_str().unwrap_or("?"),
        if lyrics["isSynced"].as_bool().unwrap_or(false) {
            green("sincronizada")
        } else {
            dim("sin timestamps").to_string()
        },
        lyrics["lines"].as_array().map(Vec::len).unwrap_or(0),
        if lyrics["hasWordTiming"].as_bool().unwrap_or(false) {
            " · karaoke"
        } else {
            ""
        }
    );
}

fn print_analysis(analysis: &Value) {
    let confidence = analysis["moodConfidence"].as_f64().unwrap_or(0.0) * 100.0;
    println!(
        "{} ({}, {:.0}% confianza) · {:.0} BPM · {}",
        bold(analysis["moodLabel"].as_str().unwrap_or("—")),
        analysis["moodSource"].as_str().unwrap_or("dsp"),
        confidence,
        analysis["bpm"].as_f64().unwrap_or(0.0),
        analysis["key"].as_str().unwrap_or("—")
    );
    println!(
        "energía {:.2} · valencia {:.2} · arousal {:.2}{}",
        analysis["energy"].as_f64().unwrap_or(0.0),
        analysis["valence"].as_f64().unwrap_or(0.0),
        analysis["arousal"].as_f64().unwrap_or(0.0),
        if analysis["sampled"].as_bool().unwrap_or(false) {
            " · muestra parcial"
        } else {
            ""
        }
    );
}

fn track_line(track: &Value) -> String {
    let artists = track["artists"]
        .as_array()
        .map(|artists| {
            artists
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    format!(
        "{:>6}  {} — {}  {}",
        track["id"].as_i64().unwrap_or(0),
        track["title"].as_str().unwrap_or("?"),
        if artists.is_empty() { "—" } else { &artists },
        dim(&fmt_duration(track["durationMs"].as_u64().unwrap_or(0)))
    )
}

fn fmt_duration(ms: u64) -> String {
    let total_seconds = ms / 1000;
    format!("{}:{:02}", total_seconds / 60, total_seconds % 60)
}

fn value_or(value: &Value, fallback: &str) -> String {
    match value {
        Value::Null => fallback.to_string(),
        Value::String(text) if text.is_empty() => fallback.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn read_file(path: &std::path::Path) -> Result<String, CliError> {
    std::fs::read_to_string(path)
        .map_err(|err| CliError::Usage(format!("No pude leer {}: {err}", path.display())))
}

fn job_id_of(value: &Value) -> Result<String, CliError> {
    value["jobId"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| CliError::Other("La app no devolvió jobId".into()))
}

fn wait_with_progress(agent: &Agent, job_id: &str, json: bool) -> Result<Value, CliError> {
    if json {
        return agent.wait_job(job_id, |_| {});
    }
    let mut last_line = String::new();
    let job = agent.wait_job(job_id, |job| {
        let line = format!(
            "{:.0}% {}",
            job["progress"].as_f64().unwrap_or(0.0) * 100.0,
            job["message"].as_str().unwrap_or("")
        );
        if line != last_line {
            eprint!("\r{line:<70}");
            last_line = line;
        }
    });
    eprintln!();
    job
}

/// Rebuilds an LRC from the API's parsed lines (used by `lyrics export`).
fn lrc_from_lines(lyrics: &Value) -> String {
    let lines = lyrics["lines"].as_array().cloned().unwrap_or_default();
    if lines.is_empty() {
        return lyrics["text"].as_str().unwrap_or("").to_string();
    }
    let mut out = String::new();
    for line in lines {
        let ms = line["timeMs"].as_u64().unwrap_or(0);
        out.push_str(&format!(
            "[{:02}:{:02}.{:02}]{}",
            ms / 60_000,
            (ms / 1000) % 60,
            (ms % 1000) / 10,
            line["text"].as_str().unwrap_or("")
        ));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_values_are_percent_encoded() {
        assert_eq!(api::encode("joseanlog"), "joseanlog");
        assert_eq!(api::encode("La Casa Verde"), "La%20Casa%20Verde");
        assert_eq!(api::encode("canción/ñ"), "canci%C3%B3n%2F%C3%B1");
    }

    #[test]
    fn lrc_export_rebuilds_timestamps() {
        let lyrics = json!({
            "lines": [
                { "timeMs": 14850u64, "text": "Hola" },
                { "timeMs": 61750u64, "text": "Mundo" }
            ]
        });
        assert_eq!(lrc_from_lines(&lyrics), "[00:14.85]Hola\n[01:01.75]Mundo\n");
    }

    #[test]
    fn lrc_export_falls_back_to_plain_text() {
        let lyrics = json!({ "lines": [], "text": "sin timestamps" });
        assert_eq!(lrc_from_lines(&lyrics), "sin timestamps");
    }

    #[test]
    fn cli_parses_the_documented_commands() {
        let cli = Cli::try_parse_from(["ciacco", "status", "--json"]).unwrap();
        assert!(cli.json);
        let cli = Cli::try_parse_from(["ciacco", "control", "seek", "30"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Control {
                command: ControlCommand::Seek { seconds }
            } if (seconds - 30.0).abs() < f64::EPSILON
        ));
        let cli =
            Cli::try_parse_from(["ciacco", "playlist", "create", "Noche", "--tracks", "1,2,3"])
                .unwrap();
        assert!(matches!(
            cli.command,
            Commands::Playlist {
                command: PlaylistCommand::Create { tracks, .. }
            } if tracks == vec![1, 2, 3]
        ));
        assert!(Cli::try_parse_from(["ciacco", "play"]).is_err());
    }
}
