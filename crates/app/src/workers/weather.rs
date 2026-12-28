//! Worker de clima: cache local, consentimento de localização, backoff e busca de cidades.
//!
//! Toda chamada de rede (clima, localização por IP e geocodificação) acontece nesta
//! thread. `LocationSetting::Unset` nunca chama rede; `Manual` usa o lugar salvo sem
//! HTTP; só `Ip` passa pelos provedores de IP, reutilizando o lugar por 24 h.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use monitor_core::config::{Language, LocationSetting, Place, PlaceSource, RefreshConfig};
use monitor_core::i18n::strings;
use monitor_core::net::HttpClient;
use monitor_core::ui_ipc::WeatherView;
use monitor_core::weather::{
    MAX_RETRY_AFTER_SECS, STALE_AFTER_SECS, VERY_OLD_AFTER_SECS, WEATHER_ATTRIBUTION,
    WEATHER_CACHE_SCHEMA, WeatherCache, WeatherEngine, WeatherError, WeatherNow, WeatherProviderId,
    age_state, backoff_delay, jitter_factor_now,
};

use crate::state::{weather_loading, weather_needs_location, weather_offline, weather_ready};

enum WeatherCommand {
    Configure {
        location: LocationSetting,
        refresh: RefreshConfig,
        language: Language,
    },
    RefreshNow,
    Search {
        query: String,
        reply: Sender<Result<Vec<Place>, WeatherError>>,
    },
    Shutdown,
}

/// Tempo máximo que `shutdown` espera a thread de clima encerrar sozinha.
///
/// Um worker ocioso sai em poucos milissegundos; um worker preso em HTTP pode
/// levar até ~32 s (três provedores de IP + clima + busca, 8 s cada). Passado
/// o prazo, a thread é destacada: o processo encerra logo em seguida e o
/// thread é limitado pelos timeouts do cliente HTTP.
const SHUTDOWN_GRACE: Duration = Duration::from_millis(100);

/// Controle da thread de clima.
pub struct WeatherWorker {
    commands: Sender<WeatherCommand>,
    join: Option<JoinHandle<()>>,
    finished: Arc<AtomicBool>,
}

impl WeatherWorker {
    /// Aplica localização, intervalos e idioma; cancela a espera e recalcula o próximo fetch.
    pub fn configure(&self, location: LocationSetting, refresh: RefreshConfig, language: Language) {
        let _ = self.commands.send(WeatherCommand::Configure {
            location,
            refresh,
            language,
        });
    }

    /// Pede uma tentativa imediata de clima (o descanso de 5 min é do coordenador).
    pub fn refresh_now(&self) {
        let _ = self.commands.send(WeatherCommand::RefreshNow);
    }

    /// Executa a busca de cidades na própria thread de clima e responde por `reply`.
    pub fn search(&self, query: String, reply: Sender<Result<Vec<Place>, WeatherError>>) {
        if let Err(mpsc::SendError(WeatherCommand::Search { reply, .. })) =
            self.commands.send(WeatherCommand::Search { query, reply })
        {
            let _ = reply.send(Err(WeatherError::InvalidResponse(
                "weather worker unavailable".to_string(),
            )));
        }
    }

    /// Sinaliza parada e espera a thread encerrar por até [`SHUTDOWN_GRACE`].
    ///
    /// Worker ocioso (ou em busca/fetch já retornando) termina e é juntado
    /// normalmente. Worker bloqueado em HTTP é destacado para não travar a
    /// saída do app (WM_DESTROY, bandeja e mutex de instância única). Idempotente.
    pub fn shutdown(&mut self) {
        let _ = self.commands.send(WeatherCommand::Shutdown);
        let Some(join) = self.join.take() else {
            return;
        };
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        while !join.is_finished() && !self.finished.load(Ordering::SeqCst) {
            if Instant::now() >= deadline {
                crate::debug_log("clima: worker ocupado em rede; encerrando sem esperar");
                // O JoinHandle é solto aqui: a thread fica destacada e o
                // processo a encerra ao sair.
                return;
            }
            thread::sleep(Duration::from_millis(2));
        }
        let _ = join.join();
    }
}

impl Drop for WeatherWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Sobe a thread de clima no modo real, com cliente HTTP e cache em `cache_path`.
pub fn spawn(
    client: Arc<dyn HttpClient>,
    cache_path: PathBuf,
    updates: Sender<WeatherView>,
) -> WeatherWorker {
    let engine = WeatherEngine::new(client, cache_path);
    spawn_mode(Mode::Real(engine), updates)
}

/// Sobe a thread de clima no modo `MONITOR_DE_BARRA_FAKE=1`: 28 °C fixos, lista
/// fixa de cidades para busca, sem rede e sem arquivo de cache.
pub fn spawn_fake(updates: Sender<WeatherView>) -> WeatherWorker {
    spawn_mode(Mode::Fake, updates)
}

fn spawn_mode(mode: Mode, updates: Sender<WeatherView>) -> WeatherWorker {
    let (commands, rx) = mpsc::channel::<WeatherCommand>();
    let finished = Arc::new(AtomicBool::new(false));
    let thread_finished = Arc::clone(&finished);
    let join = thread::Builder::new()
        .name("monitor-weather".to_owned())
        .spawn(move || {
            worker_loop(mode, updates, rx);
            thread_finished.store(true, Ordering::SeqCst);
        })
        .ok();
    if join.is_none() {
        crate::debug_log("clima: falha ao criar a thread");
        finished.store(true, Ordering::SeqCst);
    }
    WeatherWorker {
        commands,
        join,
        finished,
    }
}

enum Mode {
    Real(WeatherEngine),
    Fake,
}

struct Cached {
    place: Option<Place>,
    weather: WeatherNow,
    fetched_at_unix: i64,
    located_at_unix: i64,
}

struct WorkerState {
    mode: Mode,
    fake: bool,
    location: LocationSetting,
    refresh: RefreshConfig,
    language: Language,
    configured: bool,
    cached: Option<Cached>,
    failures: u32,
    force_fetch: bool,
    next_fetch_at: Option<i64>,
    last_emitted: Option<WeatherView>,
    /// Incrementada quando a localização efetiva muda; resultados de fetches
    /// iniciados com geração anterior são descartados.
    generation: u64,
    /// Força a publicação do estado atual (ex.: `Loading`/`needs-location`) antes
    /// de um fetch imediato, para não deixar o clima da localização antiga na tela.
    announce: bool,
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs().min(i64::MAX as u64) as i64)
        .unwrap_or(0)
}

fn same_place(left: &Place, right: &Place) -> bool {
    left.name == right.name
        && (left.latitude - right.latitude).abs() < 1e-6
        && (left.longitude - right.longitude).abs() < 1e-6
}

fn fake_places() -> Vec<Place> {
    const CITIES: [(&str, &str, f64, f64, &str); 10] = [
        (
            "São Paulo",
            "São Paulo",
            -23.55,
            -46.63,
            "America/Sao_Paulo",
        ),
        (
            "Rio de Janeiro",
            "Rio de Janeiro",
            -22.91,
            -43.17,
            "America/Sao_Paulo",
        ),
        (
            "Belo Horizonte",
            "Minas Gerais",
            -19.92,
            -43.94,
            "America/Sao_Paulo",
        ),
        ("Curitiba", "Paraná", -25.43, -49.27, "America/Sao_Paulo"),
        (
            "Porto Alegre",
            "Rio Grande do Sul",
            -30.03,
            -51.23,
            "America/Sao_Paulo",
        ),
        ("Salvador", "Bahia", -12.97, -38.50, "America/Bahia"),
        ("Recife", "Pernambuco", -8.05, -34.88, "America/Recife"),
        ("Fortaleza", "Ceará", -3.73, -38.53, "America/Fortaleza"),
        (
            "Brasília",
            "Distrito Federal",
            -15.79,
            -47.88,
            "America/Sao_Paulo",
        ),
        ("Campinas", "São Paulo", -22.91, -47.06, "America/Sao_Paulo"),
    ];
    CITIES
        .into_iter()
        .map(|(name, admin1, latitude, longitude, timezone)| Place {
            name: name.to_string(),
            admin1: Some(admin1.to_string()),
            country_code: Some("BR".to_string()),
            latitude,
            longitude,
            timezone: Some(timezone.to_string()),
            source: PlaceSource::Manual,
        })
        .collect()
}

fn fold_search(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .map(|character| match character {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

fn fake_ip_place() -> Place {
    let mut place = fake_places()
        .into_iter()
        .next()
        .expect("lista fake não vazia");
    place.source = PlaceSource::IpWhoIs;
    place
}

fn fake_weather(now: i64) -> WeatherNow {
    WeatherNow {
        temp_c: 28.0,
        code: 0,
        is_day: true,
        observed_at_unix: now,
        utc_offset_seconds: -3 * 3600,
        timezone: "America/Sao_Paulo".to_string(),
        provider: WeatherProviderId::OpenMeteo,
        attribution: WEATHER_ATTRIBUTION,
    }
}

impl WorkerState {
    fn new(mode: Mode) -> Self {
        let fake = matches!(mode, Mode::Fake);
        Self {
            mode,
            fake,
            location: LocationSetting::Unset,
            refresh: RefreshConfig::default(),
            language: Language::default(),
            configured: false,
            cached: None,
            failures: 0,
            force_fetch: false,
            next_fetch_at: None,
            last_emitted: None,
            generation: 0,
            announce: false,
        }
    }

    fn current_view(&self, now: i64) -> WeatherView {
        if self.fake {
            return match &self.cached {
                Some(cached) => weather_ready(
                    self.language,
                    cached.place.as_ref(),
                    &cached.weather,
                    cached.fetched_at_unix,
                    age_state(Some(cached.fetched_at_unix), now),
                ),
                None => weather_loading(self.language),
            };
        }
        if matches!(self.location, LocationSetting::Unset) {
            return weather_needs_location(self.language);
        }
        match &self.cached {
            Some(cached) => weather_ready(
                self.language,
                cached.place.as_ref(),
                &cached.weather,
                cached.fetched_at_unix,
                age_state(Some(cached.fetched_at_unix), now),
            ),
            None if self.failures > 0 => weather_offline(self.language),
            None => weather_loading(self.language),
        }
    }

    fn emit_current(&mut self, now: i64, updates: &Sender<WeatherView>) -> bool {
        if !self.configured {
            return true;
        }
        let view = self.current_view(now);
        if self.last_emitted.as_ref() == Some(&view) {
            return true;
        }
        if updates.send(view.clone()).is_err() {
            return false;
        }
        self.last_emitted = Some(view);
        true
    }

    fn next_action(&self, now: i64) -> Option<i64> {
        if !self.configured {
            return None;
        }
        if !self.fake && matches!(self.location, LocationSetting::Unset) {
            return None;
        }
        if self.force_fetch {
            return Some(now);
        }
        let mut next = self.next_fetch_at;
        if let Some(cached) = &self.cached {
            for mark in [STALE_AFTER_SECS, VERY_OLD_AFTER_SECS]
                .map(|delta| cached.fetched_at_unix.saturating_add(delta))
            {
                if mark > now {
                    next = Some(next.map_or(mark, |current| current.min(mark)));
                }
            }
        }
        next
    }

    fn fetch_due(&self, now: i64) -> bool {
        self.force_fetch || self.next_fetch_at.is_some_and(|at| at <= now)
    }

    fn configure(
        &mut self,
        location: LocationSetting,
        refresh: RefreshConfig,
        language: Language,
        now: i64,
    ) {
        let location_changed = self.location != location;
        let interval_changed = self.refresh.weather_mins != refresh.weather_mins;
        let language_changed = self.language != language;
        if self.configured && !location_changed && !interval_changed && !language_changed {
            return;
        }
        let first = !self.configured;
        self.configured = true;
        self.location = location.clone();
        self.refresh = refresh;
        self.language = language;
        if location_changed || first {
            self.generation = self.generation.wrapping_add(1);
        }
        // Numa troca de localização já configurada (fora do modo fake, que busca na
        // hora), publica imediatamente `Loading`, o cache da nova localização ou
        // `Localização não definida` antes de qualquer fetch poder bloquear em HTTP.
        if !first && (location_changed || language_changed) && !self.fake {
            self.announce = true;
        }

        if self.fake {
            if location_changed || first {
                self.cached = None;
                self.failures = 0;
                self.force_fetch = true;
                self.next_fetch_at = Some(now);
            } else if interval_changed {
                self.reschedule_after_interval(now);
            }
            return;
        }

        if matches!(location, LocationSetting::Unset) {
            self.cached = None;
            self.failures = 0;
            self.force_fetch = false;
            self.next_fetch_at = None;
            return;
        }

        if location_changed || first {
            self.failures = 0;
            self.cached = self.load_matching_cache(&location);
            self.force_fetch = false;
            if self.cached.is_some() {
                self.reschedule_after_interval(now);
            } else {
                self.force_fetch = true;
                self.next_fetch_at = Some(now);
            }
        } else if interval_changed {
            self.reschedule_after_interval(now);
        }
    }

    fn reschedule_after_interval(&mut self, now: i64) {
        let interval_secs = i64::from(self.refresh.weather_mins.max(1)) * 60;
        match &self.cached {
            Some(cached) => {
                let next = cached.fetched_at_unix.saturating_add(interval_secs);
                self.next_fetch_at = Some(next);
                if next <= now {
                    self.force_fetch = true;
                }
            }
            None => {
                self.force_fetch = true;
                self.next_fetch_at = Some(now);
            }
        }
    }

    fn request_refresh(&mut self) {
        if !self.configured {
            return;
        }
        if !self.fake && matches!(self.location, LocationSetting::Unset) {
            return;
        }
        self.force_fetch = true;
    }

    fn load_matching_cache(&self, location: &LocationSetting) -> Option<Cached> {
        let Mode::Real(engine) = &self.mode else {
            return None;
        };
        let cache = engine.load_cache()?;
        let weather = cache.weather?;
        let fetched_at_unix = cache.fetched_at_unix?;
        let place = cache.place;
        let matches = match location {
            LocationSetting::Manual { place: wanted } => same_place(wanted, &place),
            LocationSetting::Ip => matches!(
                place.source,
                PlaceSource::IpWhoIs | PlaceSource::IpData | PlaceSource::FreeIpApi
            ),
            LocationSetting::Unset => false,
        };
        if !matches {
            return None;
        }
        Some(Cached {
            place: Some(place),
            weather,
            fetched_at_unix,
            located_at_unix: cache.located_at_unix,
        })
    }

    fn schedule_failure(&mut self, error: &WeatherError, now: i64) {
        let mut delay = backoff_delay(self.failures, jitter_factor_now());
        if let Some(retry_after) = error.retry_after_secs() {
            // Defesa extra além do parser: nenhum Retry-After passa do teto de 30 min.
            let capped = retry_after.min(MAX_RETRY_AFTER_SECS as u64);
            delay = delay.max(Duration::from_secs(capped));
        }
        let secs = delay
            .as_secs()
            .saturating_add(u64::from(delay.subsec_nanos() > 0));
        self.next_fetch_at = Some(now.saturating_add(secs.min(i64::MAX as u64) as i64));
    }

    fn emit(&mut self, view: WeatherView, updates: &Sender<WeatherView>) {
        if self.last_emitted.as_ref() != Some(&view) && updates.send(view.clone()).is_ok() {
            self.last_emitted = Some(view);
        }
    }

    fn perform_fake_fetch(&mut self, now: i64, updates: &Sender<WeatherView>) {
        self.force_fetch = false;
        let place = match &self.location {
            LocationSetting::Manual { place } => Some(place.clone()),
            LocationSetting::Ip => Some(fake_ip_place()),
            LocationSetting::Unset => None,
        };
        let weather = fake_weather(now);
        self.cached = Some(Cached {
            place: place.clone(),
            weather: weather.clone(),
            fetched_at_unix: now,
            located_at_unix: now,
        });
        self.failures = 0;
        let interval_secs = i64::from(self.refresh.weather_mins.max(1)) * 60;
        self.next_fetch_at = Some(now.saturating_add(interval_secs));
        let freshness = age_state(Some(now), now);
        let view = weather_ready(self.language, place.as_ref(), &weather, now, freshness);
        self.emit(view, updates);
    }

    /// Faz a parte bloqueante (rede) do fetch real, sem alterar o estado publicado.
    fn run_fetch(&mut self, now: i64) -> FetchOutcome {
        self.force_fetch = false;
        if matches!(self.location, LocationSetting::Unset) {
            return FetchOutcome::Skipped;
        }

        let location = self.location.clone();
        let resolved = match &mut self.mode {
            Mode::Real(engine) => engine.resolve_location(&location, now, false),
            Mode::Fake => unreachable!(),
        };
        let place = match resolved {
            Ok(Some(place)) => place,
            Ok(None) => return FetchOutcome::Skipped,
            Err(error) => return FetchOutcome::Failed(error),
        };

        let fetched = match &mut self.mode {
            Mode::Real(engine) => engine.fetch_weather(&place),
            Mode::Fake => unreachable!(),
        };
        match fetched {
            Ok(weather) => FetchOutcome::Ready { place, weather },
            Err(error) => FetchOutcome::Failed(error),
        }
    }

    /// Aplica o resultado de `run_fetch` se a geração de configuração ainda for a mesma.
    fn commit_fetch(&mut self, outcome: FetchOutcome, now: i64) {
        match outcome {
            FetchOutcome::Skipped => {
                self.next_fetch_at = None;
            }
            FetchOutcome::Failed(error) => {
                self.failures = self.failures.saturating_add(1);
                self.schedule_failure(&error, now);
            }
            FetchOutcome::Ready { place, weather } => {
                let located_at_unix = match &self.cached {
                    Some(cached)
                        if cached
                            .place
                            .as_ref()
                            .is_some_and(|previous| same_place(previous, &place)) =>
                    {
                        cached.located_at_unix
                    }
                    _ => now,
                };
                let cache = WeatherCache {
                    schema_version: WEATHER_CACHE_SCHEMA,
                    place: place.clone(),
                    located_at_unix,
                    weather: Some(weather.clone()),
                    fetched_at_unix: Some(now),
                };
                if let Mode::Real(engine) = &mut self.mode {
                    let _ = engine.save_cache(&cache);
                }
                self.cached = Some(Cached {
                    place: Some(place),
                    weather,
                    fetched_at_unix: now,
                    located_at_unix,
                });
                self.failures = 0;
                let interval_secs = i64::from(self.refresh.weather_mins.max(1)) * 60;
                self.next_fetch_at = Some(now.saturating_add(interval_secs));
            }
        }
    }

    fn search(&self, query: &str) -> Result<Vec<Place>, WeatherError> {
        if self.fake {
            let trimmed = query.trim();
            if trimmed.chars().count() < 3 {
                return Err(WeatherError::InvalidInput(
                    strings(self.language).error_search_min_chars.to_string(),
                ));
            }
            let needle = fold_search(trimmed);
            return Ok(fake_places()
                .into_iter()
                .filter(|place| fold_search(&place.name).contains(&needle))
                .take(5)
                .collect());
        }
        match &self.mode {
            Mode::Real(engine) => engine.search_places(query, self.language),
            Mode::Fake => unreachable!(),
        }
    }
}

enum FetchOutcome {
    /// Nada a fazer (por exemplo, sem localização).
    Skipped,
    /// Falha ao resolver a localização ou buscar o clima.
    Failed(WeatherError),
    /// Clima obtido para o lugar resolvido.
    Ready { place: Place, weather: WeatherNow },
}

/// Aplica um comando; devolve `false` quando o worker deve encerrar.
fn handle_command(state: &mut WorkerState, command: WeatherCommand) -> bool {
    match command {
        WeatherCommand::Configure {
            location,
            refresh,
            language,
        } => {
            state.configure(location, refresh, language, unix_now());
        }
        WeatherCommand::RefreshNow => state.request_refresh(),
        WeatherCommand::Search { query, reply } => {
            let result = state.search(&query);
            let _ = reply.send(result);
        }
        WeatherCommand::Shutdown => return false,
    }
    true
}

fn worker_loop(mode: Mode, updates: Sender<WeatherView>, rx: Receiver<WeatherCommand>) {
    let mut state = WorkerState::new(mode);
    // Comandos que chegaram durante um fetch bloqueado e não podem ser aplicados
    // antes de confirmar o resultado (busca e encerramento).
    let mut deferred: VecDeque<WeatherCommand> = VecDeque::new();
    loop {
        let now = unix_now();
        let due = state.next_action(now);
        let fetch_now = due.is_some_and(|at| at <= now) && state.fetch_due(now);
        // Sem cache não vale a pena publicar "carregando" antes de um fetch imediato,
        // exceto quando `announce` marca uma troca de localização que precisa apagar
        // o clima antigo na hora.
        if (state.announce || state.cached.is_some() || !fetch_now)
            && !state.emit_current(now, &updates)
        {
            return;
        }
        state.announce = false;
        if !deferred.is_empty() {
            while let Some(command) = deferred.pop_front() {
                if !handle_command(&mut state, command) {
                    return;
                }
            }
            continue;
        }
        if let Some(at) = due
            && at <= now
        {
            if fetch_now {
                if state.fake {
                    state.perform_fake_fetch(now, &updates);
                } else {
                    let generation = state.generation;
                    let outcome = state.run_fetch(now);
                    // Comandos enfileirados enquanto o HTTP estava bloqueado são
                    // aplicados antes de confirmar o resultado: um `Configure` pode ter
                    // mudado a localização (ou limpado) e tornado este fetch obsoleto.
                    loop {
                        match rx.try_recv() {
                            Ok(WeatherCommand::Configure {
                                location,
                                refresh,
                                language,
                            }) => {
                                state.configure(location, refresh, language, unix_now());
                            }
                            Ok(WeatherCommand::RefreshNow) => state.request_refresh(),
                            Ok(other) => deferred.push_back(other),
                            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
                        }
                    }
                    if state.generation == generation {
                        state.commit_fetch(outcome, now);
                    }
                }
            }
            continue;
        }
        match due {
            Some(at) => {
                let wait = Duration::from_secs((at - now).max(1) as u64);
                match rx.recv_timeout(wait) {
                    Ok(command) => {
                        if !handle_command(&mut state, command) {
                            return;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            None => match rx.recv() {
                Ok(command) => {
                    if !handle_command(&mut state, command) {
                        return;
                    }
                }
                Err(_) => return,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    use monitor_core::domain::IndicatorState;
    use monitor_core::net::{HttpError, HttpResponse};
    use monitor_core::weather::Freshness;
    use monitor_core::weather::cache::{load_cache, save_cache};

    use super::*;

    const OPEN_METEO_FIXTURE: &str = include_str!("../../../core/tests/fixtures/open_meteo.json");
    const IPWHO_FIXTURE: &str = include_str!("../../../core/tests/fixtures/ipwho.json");

    type Responder = dyn Fn(&str) -> Result<HttpResponse, HttpError> + Send + Sync;

    struct RecordingClient {
        calls: Arc<Mutex<Vec<String>>>,
        responder: Box<Responder>,
    }

    impl RecordingClient {
        fn new<F>(calls: Arc<Mutex<Vec<String>>>, responder: F) -> Arc<Self>
        where
            F: Fn(&str) -> Result<HttpResponse, HttpError> + Send + Sync + 'static,
        {
            Arc::new(Self {
                calls,
                responder: Box::new(responder),
            })
        }
    }

    impl HttpClient for RecordingClient {
        fn get(&self, url: &str, _headers: &[(&str, &str)]) -> Result<HttpResponse, HttpError> {
            self.calls.lock().unwrap().push(url.to_string());
            (self.responder)(url)
        }
    }

    fn json_response(body: &str) -> HttpResponse {
        HttpResponse {
            status: 200,
            headers: vec![("Content-Type".to_string(), "application/json".to_string())],
            body: body.as_bytes().to_vec(),
        }
    }

    fn error_response(status: u16) -> HttpResponse {
        HttpResponse {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "monitor-app-weather-{tag}-{}-{n}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &std::path::PathBuf {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn manual_place() -> Place {
        Place {
            name: "São Paulo".to_string(),
            admin1: Some("São Paulo".to_string()),
            country_code: Some("BR".to_string()),
            latitude: -23.55,
            longitude: -46.63,
            timezone: Some("America/Sao_Paulo".to_string()),
            source: PlaceSource::Manual,
        }
    }

    fn other_place() -> Place {
        Place {
            name: "Rio de Janeiro".to_string(),
            admin1: Some("Rio de Janeiro".to_string()),
            country_code: Some("BR".to_string()),
            latitude: -22.91,
            longitude: -43.17,
            timezone: Some("America/Sao_Paulo".to_string()),
            source: PlaceSource::Manual,
        }
    }

    fn open_meteo_with_temp(temp: f32) -> HttpResponse {
        json_response(&OPEN_METEO_FIXTURE.replace(
            "\"temperature_2m\": 29.3",
            &format!("\"temperature_2m\": {temp}"),
        ))
    }

    fn recv_view(rx: &Receiver<WeatherView>) -> WeatherView {
        rx.recv_timeout(Duration::from_secs(5))
            .expect("view de clima")
    }

    fn drain_views(rx: &Receiver<WeatherView>, wait: Duration) -> Vec<WeatherView> {
        let mut views = Vec::new();
        while let Ok(view) = rx.recv_timeout(wait) {
            views.push(view);
        }
        views
    }

    #[test]
    fn unset_location_emits_needs_location_without_http() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let client = RecordingClient::new(calls.clone(), |_| Ok(error_response(500)));
        let dir = TempDir::new("unset");
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn(client, dir.path().join("weather-cache.json"), tx);
        worker.configure(
            LocationSetting::Unset,
            RefreshConfig::default(),
            Language::English,
        );
        let view = recv_view(&rx);
        assert_eq!(view.state, IndicatorState::Unavailable);
        assert!(view.label.contains("Location not set"), "{view:?}");
        assert_eq!(view.place, None);

        worker.refresh_now();
        std::thread::sleep(Duration::from_millis(80));
        assert!(
            calls.lock().unwrap().is_empty(),
            "{:?}",
            calls.lock().unwrap()
        );
        assert!(rx.try_recv().is_err());
        worker.shutdown();
    }

    #[test]
    fn manual_location_fetches_weather_and_writes_cache() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let client = RecordingClient::new(calls.clone(), |url| {
            if url.starts_with("https://api.open-meteo.com/") {
                Ok(json_response(OPEN_METEO_FIXTURE))
            } else {
                Ok(error_response(500))
            }
        });
        let dir = TempDir::new("manual");
        let cache_path = dir.path().join("weather-cache.json");
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn(client, cache_path.clone(), tx);
        worker.configure(
            LocationSetting::Manual {
                place: manual_place(),
            },
            RefreshConfig::default(),
            Language::English,
        );
        let view = recv_view(&rx);
        assert_eq!(view.freshness, Freshness::Fresh);
        assert!(matches!(
            view.state,
            IndicatorState::Ok | IndicatorState::Stale
        ));
        assert!(view.temp_c.is_some());
        assert_eq!(
            view.place.as_ref().map(|p| p.name.as_str()),
            Some("São Paulo")
        );
        assert_eq!(view.label, "Clear sky");

        let urls = calls.lock().unwrap().clone();
        assert_eq!(urls.len(), 1, "{urls:?}");
        assert!(
            urls[0].starts_with("https://api.open-meteo.com/"),
            "{urls:?}"
        );
        assert!(!urls.iter().any(|url| url.contains("ipwho")), "{urls:?}");

        let cache = load_cache(&cache_path).expect("cache gravado");
        assert!(cache.weather.is_some());
        assert_eq!(cache.place.name, "São Paulo");
        assert_eq!(cache.weather.as_ref().map(|w| w.temp_c), view.temp_c);
        worker.shutdown();
    }

    #[test]
    fn network_failure_without_cache_emits_offline_after_one_attempt() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let client = RecordingClient::new(calls.clone(), |url| {
            if url.starts_with("https://api.open-meteo.com/") {
                Ok(error_response(503))
            } else {
                Ok(error_response(500))
            }
        });
        let dir = TempDir::new("fail");
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn(client, dir.path().join("weather-cache.json"), tx);
        worker.configure(
            LocationSetting::Manual {
                place: manual_place(),
            },
            RefreshConfig::default(),
            Language::English,
        );
        let view = recv_view(&rx);
        assert_eq!(view.state, IndicatorState::Unavailable);
        assert_eq!(view.temp_c, None);
        assert_eq!(view.label, "No connection");
        let urls = calls.lock().unwrap().clone();
        assert_eq!(urls.len(), 1, "uma tentativa e depois backoff: {urls:?}");
        assert!(!urls.iter().any(|url| url.contains("ipwho")), "{urls:?}");
        worker.shutdown();
    }

    #[test]
    fn ip_location_uses_consent_gate_and_reuses_cache() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let client = RecordingClient::new(calls.clone(), |url| {
            if url.starts_with("https://ipwho.is/") {
                Ok(json_response(IPWHO_FIXTURE))
            } else if url.starts_with("https://api.open-meteo.com/") {
                Ok(json_response(OPEN_METEO_FIXTURE))
            } else {
                Ok(error_response(500))
            }
        });
        let dir = TempDir::new("ip");
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn(client, dir.path().join("weather-cache.json"), tx);
        worker.configure(
            LocationSetting::Ip,
            RefreshConfig::default(),
            Language::English,
        );
        let view = recv_view(&rx);
        assert_eq!(
            view.place.as_ref().map(|p| p.name.as_str()),
            Some("Belo Horizonte")
        );
        assert_eq!(
            view.place.as_ref().map(|p| p.source),
            Some(PlaceSource::IpWhoIs)
        );
        {
            let urls = calls.lock().unwrap();
            assert_eq!(urls.len(), 2, "{urls:?}");
            assert!(urls[0].starts_with("https://ipwho.is/"), "{urls:?}");
            assert!(
                urls[1].starts_with("https://api.open-meteo.com/"),
                "{urls:?}"
            );
        }

        // Refresh manual dentro de 24 h não repete a consulta de IP.
        worker.refresh_now();
        let deadline = Instant::now() + Duration::from_secs(3);
        while calls.lock().unwrap().len() < 3 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        {
            let urls = calls.lock().unwrap();
            assert_eq!(urls.len(), 3, "{urls:?}");
            assert!(
                urls[2].starts_with("https://api.open-meteo.com/"),
                "{urls:?}"
            );
            assert!(!urls[2].contains("ipwho"), "{urls:?}");
        }
        worker.shutdown();
    }

    #[test]
    fn location_change_without_matching_cache_emits_loading_before_blocked_fetch() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (entered_tx, entered_rx) = mpsc::channel();
        let entered_tx = Mutex::new(entered_tx);
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        let client = RecordingClient::new(calls.clone(), move |url| {
            if url.contains("latitude=-22.91") {
                if let Ok(sender) = entered_tx.lock() {
                    let _ = sender.send(());
                }
                if let Ok(receiver) = release_rx.lock() {
                    let _ = receiver.recv_timeout(Duration::from_secs(10));
                }
                Ok(open_meteo_with_temp(17.0))
            } else {
                Ok(open_meteo_with_temp(29.3))
            }
        });
        let dir = TempDir::new("location-change-loading");
        let cache_path = dir.path().join("weather-cache.json");
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn(client, cache_path.clone(), tx);
        worker.configure(
            LocationSetting::Manual {
                place: manual_place(),
            },
            RefreshConfig::default(),
            Language::English,
        );
        let first = recv_view(&rx);
        assert_eq!(
            first.place.as_ref().map(|place| place.name.as_str()),
            Some("São Paulo")
        );
        assert_eq!(first.temp_c, Some(29.3));

        // Troca para outro lugar sem cache: o clima antigo não pode continuar na tela
        // enquanto o HTTP do novo lugar está bloqueado.
        worker.configure(
            LocationSetting::Manual {
                place: other_place(),
            },
            RefreshConfig::default(),
            Language::English,
        );
        entered_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("worker entrou no HTTP do novo lugar");
        let loading = recv_view(&rx);
        assert_eq!(loading.state, IndicatorState::Loading);
        assert_eq!(loading.temp_c, None);
        assert_eq!(loading.place, None);
        assert_eq!(loading.label, "Loading");

        release_tx.send(()).expect("liberar HTTP");
        let final_view = recv_view(&rx);
        assert_eq!(
            final_view.place.as_ref().map(|place| place.name.as_str()),
            Some("Rio de Janeiro")
        );
        assert_eq!(final_view.temp_c, Some(17.0));
        assert_eq!(final_view.state, IndicatorState::Ok);
        let extra = drain_views(&rx, Duration::from_millis(80));
        assert!(
            extra.is_empty(),
            "não pode reaparecer o clima antigo: {extra:?}"
        );
        let cache = load_cache(&cache_path).expect("cache gravado");
        assert_eq!(cache.place.name, "Rio de Janeiro");
        worker.shutdown();
    }

    #[test]
    fn clear_location_during_blocked_fetch_discards_result_and_emits_needs_location() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (entered_tx, entered_rx) = mpsc::channel();
        let entered_tx = Mutex::new(entered_tx);
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        let client = RecordingClient::new(calls.clone(), move |url| {
            if url.contains("latitude=-22.91") {
                if let Ok(sender) = entered_tx.lock() {
                    let _ = sender.send(());
                }
                if let Ok(receiver) = release_rx.lock() {
                    let _ = receiver.recv_timeout(Duration::from_secs(10));
                }
                Ok(open_meteo_with_temp(17.0))
            } else {
                Ok(open_meteo_with_temp(21.0))
            }
        });
        let dir = TempDir::new("clear-during-fetch");
        let cache_path = dir.path().join("weather-cache.json");
        let now = unix_now();
        // Cache fresca do lugar A: é o clima "antigo" visível antes da troca.
        save_cache(
            &cache_path,
            &WeatherCache {
                schema_version: WEATHER_CACHE_SCHEMA,
                place: manual_place(),
                located_at_unix: now,
                weather: Some(fake_weather(now)),
                fetched_at_unix: Some(now),
            },
        )
        .unwrap();
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn(client, cache_path.clone(), tx);
        worker.configure(
            LocationSetting::Manual {
                place: manual_place(),
            },
            RefreshConfig::default(),
            Language::English,
        );
        let cached = recv_view(&rx);
        assert_eq!(cached.temp_c, Some(28.0));
        assert_eq!(
            cached.place.as_ref().map(|place| place.name.as_str()),
            Some("São Paulo")
        );

        // Troca para B (sem cache) e, com o HTTP de B bloqueado, limpa a localização.
        worker.configure(
            LocationSetting::Manual {
                place: other_place(),
            },
            RefreshConfig::default(),
            Language::English,
        );
        entered_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("worker entrou no HTTP de B");
        let loading = recv_view(&rx);
        assert_eq!(loading.state, IndicatorState::Loading);
        assert_eq!(loading.temp_c, None);
        worker.configure(
            LocationSetting::Unset,
            RefreshConfig::default(),
            Language::English,
        );
        std::thread::sleep(Duration::from_millis(40));
        release_tx.send(()).expect("liberar HTTP de B");

        let needs = recv_view(&rx);
        assert_eq!(needs.temp_c, None);
        assert_eq!(needs.place, None);
        assert_eq!(needs.state, IndicatorState::Unavailable);
        assert!(needs.label.contains("Location not set"), "{needs:?}");
        let extra = drain_views(&rx, Duration::from_millis(100));
        assert!(
            extra
                .iter()
                .all(|view| view.place.is_none() && view.temp_c.is_none()),
            "resultado antigo não pode aparecer: {extra:?}"
        );
        // O resultado descartado não sobrescreve o cache com o lugar B.
        let cache = load_cache(&cache_path).expect("cache preservado");
        assert_eq!(cache.place.name, "São Paulo");
        assert!(
            calls
                .lock()
                .unwrap()
                .iter()
                .any(|url| url.contains("latitude=-22.91"))
        );
        worker.shutdown();
    }

    #[test]
    fn stale_inflight_fetch_result_is_discarded_after_location_change() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (entered_tx, entered_rx) = mpsc::channel();
        let entered_tx = Mutex::new(entered_tx);
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        let client = RecordingClient::new(calls.clone(), move |url| {
            if url.contains("latitude=-23.55") {
                if let Ok(sender) = entered_tx.lock() {
                    let _ = sender.send(());
                }
                if let Ok(receiver) = release_rx.lock() {
                    let _ = receiver.recv_timeout(Duration::from_secs(10));
                }
                Ok(open_meteo_with_temp(21.0))
            } else {
                Ok(open_meteo_with_temp(17.0))
            }
        });
        let dir = TempDir::new("stale-inflight");
        let cache_path = dir.path().join("weather-cache.json");
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn(client, cache_path.clone(), tx);
        worker.configure(
            LocationSetting::Manual {
                place: manual_place(),
            },
            RefreshConfig::default(),
            Language::English,
        );
        entered_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("worker entrou no HTTP de A");
        // A ainda está bloqueada; B é configurada e A retorna depois.
        worker.configure(
            LocationSetting::Manual {
                place: other_place(),
            },
            RefreshConfig::default(),
            Language::English,
        );
        std::thread::sleep(Duration::from_millis(40));
        release_tx.send(()).expect("liberar HTTP de A");

        let loading = recv_view(&rx);
        assert_eq!(loading.state, IndicatorState::Loading);
        assert_eq!(loading.temp_c, None);
        let final_view = recv_view(&rx);
        assert_eq!(
            final_view.place.as_ref().map(|place| place.name.as_str()),
            Some("Rio de Janeiro")
        );
        assert_eq!(final_view.temp_c, Some(17.0));
        let extra = drain_views(&rx, Duration::from_millis(100));
        assert!(
            extra
                .iter()
                .all(|view| view.place.as_ref().map(|p| p.name.as_str()) != Some("São Paulo")),
            "resultado antigo de A não pode ser emitido: {extra:?}"
        );
        let cache = load_cache(&cache_path).expect("cache de B");
        assert_eq!(cache.place.name, "Rio de Janeiro");
        assert_eq!(cache.weather.as_ref().map(|w| w.temp_c), Some(17.0));
        let urls = calls.lock().unwrap().clone();
        assert_eq!(urls.len(), 2, "{urls:?}");
        assert!(urls[0].contains("latitude=-23.55"), "{urls:?}");
        assert!(urls[1].contains("latitude=-22.91"), "{urls:?}");
        worker.shutdown();
    }

    #[test]
    fn fresh_cache_is_shown_before_any_network_call() {
        let dir = TempDir::new("cache");
        let cache_path = dir.path().join("weather-cache.json");
        let now = unix_now();
        let cache = WeatherCache {
            schema_version: WEATHER_CACHE_SCHEMA,
            place: manual_place(),
            located_at_unix: now,
            weather: Some(fake_weather(now)),
            fetched_at_unix: Some(now),
        };
        save_cache(&cache_path, &cache).unwrap();

        let calls = Arc::new(Mutex::new(Vec::new()));
        let client = RecordingClient::new(calls.clone(), |_| Ok(error_response(500)));
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn(client, cache_path, tx);
        worker.configure(
            LocationSetting::Manual {
                place: manual_place(),
            },
            RefreshConfig::default(),
            Language::English,
        );
        let view = recv_view(&rx);
        assert_eq!(view.state, IndicatorState::Ok);
        assert_eq!(view.temp_c, Some(28.0));
        assert_eq!(view.updated_at_unix, Some(now));
        std::thread::sleep(Duration::from_millis(80));
        assert!(
            calls.lock().unwrap().is_empty(),
            "cache fresca não chama rede"
        );
        worker.shutdown();
    }

    fn wait_finished(worker: &WeatherWorker, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if worker.finished.load(Ordering::SeqCst) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        worker.finished.load(Ordering::SeqCst)
    }

    #[test]
    fn idle_weather_worker_shutdown_joins_cleanly() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let client = RecordingClient::new(calls, |_| Ok(error_response(500)));
        let dir = TempDir::new("idle-shutdown");
        let (tx, _rx) = mpsc::channel();
        let mut worker = spawn(client, dir.path().join("weather-cache.json"), tx);
        worker.configure(
            LocationSetting::Unset,
            RefreshConfig::default(),
            Language::English,
        );
        std::thread::sleep(Duration::from_millis(50));

        let started = Instant::now();
        worker.shutdown();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(500),
            "shutdown ocioso: {elapsed:?}"
        );
        assert!(
            worker.finished.load(Ordering::SeqCst),
            "worker ocioso precisa ser juntado antes de shutdown retornar"
        );
        assert!(worker.join.is_none());
    }

    #[test]
    fn shutdown_returns_quickly_while_weather_fetch_is_blocked_in_http() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (entered_send, entered_rx) = mpsc::channel();
        let entered_tx = Mutex::new(entered_send);
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        let client = RecordingClient::new(calls.clone(), move |url| {
            if url.starts_with("https://api.open-meteo.com/") {
                if let Ok(sender) = entered_tx.lock() {
                    let _ = sender.send(());
                }
                if let Ok(receiver) = release_rx.lock() {
                    let _ = receiver.recv_timeout(Duration::from_secs(10));
                }
                Ok(error_response(503))
            } else {
                Ok(error_response(500))
            }
        });
        let dir = TempDir::new("blocked-fetch");
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn(client, dir.path().join("weather-cache.json"), tx);
        worker.configure(
            LocationSetting::Manual {
                place: manual_place(),
            },
            RefreshConfig::default(),
            Language::English,
        );

        entered_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("worker entrou no HTTP do clima");
        let started = Instant::now();
        worker.shutdown();
        let elapsed = started.elapsed();
        println!("shutdown com fetch HTTP bloqueado retornou em {elapsed:?}");
        assert!(
            elapsed < Duration::from_millis(500),
            "shutdown demorou {elapsed:?} com fetch bloqueado"
        );
        assert!(
            !worker.finished.load(Ordering::SeqCst),
            "worker ainda deveria estar bloqueado no HTTP"
        );

        release_tx.send(()).expect("liberar HTTP falso");
        assert!(
            wait_finished(&worker, Duration::from_secs(3)),
            "worker deveria encerrar depois de liberar o HTTP"
        );
        let view = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("view offline");
        assert_eq!(view.label, "No connection");
        worker.shutdown();
    }

    #[test]
    fn shutdown_returns_quickly_while_city_search_is_blocked_in_http() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (entered_tx, entered_rx) = mpsc::channel();
        let entered_tx = Mutex::new(entered_tx);
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        let client = RecordingClient::new(calls.clone(), move |url| {
            if url.starts_with("https://geocoding-api.open-meteo.com/") {
                if let Ok(sender) = entered_tx.lock() {
                    let _ = sender.send(());
                }
                if let Ok(receiver) = release_rx.lock() {
                    let _ = receiver.recv_timeout(Duration::from_secs(10));
                }
                Ok(error_response(503))
            } else {
                Ok(error_response(500))
            }
        });
        let dir = TempDir::new("blocked-search");
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn(client, dir.path().join("weather-cache.json"), tx);
        worker.configure(
            LocationSetting::Unset,
            RefreshConfig::default(),
            Language::English,
        );
        let needs = recv_view(&rx);
        assert!(needs.label.contains("Location not set"));

        let (reply_tx, reply_rx) = mpsc::channel();
        worker.search("São".to_string(), reply_tx);
        entered_rx
            .recv_timeout(Duration::from_secs(3))
            .expect("busca entrou no HTTP");
        let started = Instant::now();
        worker.shutdown();
        let elapsed = started.elapsed();
        println!("shutdown com busca HTTP bloqueada retornou em {elapsed:?}");
        assert!(
            elapsed < Duration::from_millis(500),
            "shutdown demorou {elapsed:?} com busca bloqueada"
        );
        assert!(
            !worker.finished.load(Ordering::SeqCst),
            "worker ainda deveria estar bloqueado na busca"
        );

        release_tx.send(()).expect("liberar HTTP falso");
        assert!(
            wait_finished(&worker, Duration::from_secs(3)),
            "worker deveria encerrar depois de liberar a busca"
        );
        let result = reply_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("resposta da busca");
        assert!(result.is_err(), "503 deveria virar erro: {result:?}");
        worker.shutdown();
    }

    #[test]
    fn retry_after_huge_is_clamped_and_backoff_cap_still_applies() {
        let now = 1_000_000i64;
        let mut state = WorkerState::new(Mode::Fake);
        state.failures = 1;
        // Mesmo que um erro chegue com Retry-After absurdo (sem passar pelo parser),
        // o worker limita a espera a 1800 s; o backoff da 1ª falha (48–72 s) é menor.
        state.schedule_failure(
            &WeatherError::RateLimited {
                retry_after_secs: Some(u64::MAX),
            },
            now,
        );
        assert_eq!(state.next_fetch_at, Some(now + 1800));
        state.schedule_failure(
            &WeatherError::Http {
                status: 429,
                retry_after_secs: Some(3600),
            },
            now,
        );
        assert_eq!(state.next_fetch_at, Some(now + 1800));

        // O teto do backoff continua valendo com jitter (30 min * [0,8; 1,2]) e nunca
        // regride para além dele quando o Retry-After é pequeno.
        state.failures = 10;
        state.schedule_failure(
            &WeatherError::RateLimited {
                retry_after_secs: Some(5),
            },
            now,
        );
        let at = state.next_fetch_at.expect("próximo fetch");
        assert!(at >= now + 1800 * 4 / 5, "{at}");
        assert!(at <= now + 1800 * 6 / 5, "{at}");
    }

    #[test]
    fn language_change_reemits_current_weather_without_network() {
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn_fake(tx);
        let place = manual_place();
        worker.configure(
            LocationSetting::Manual {
                place: place.clone(),
            },
            RefreshConfig::default(),
            Language::English,
        );
        let english = recv_view(&rx);
        assert_eq!(english.label, "Clear sky");
        assert!(english.description.contains("Updated at"));

        worker.configure(
            LocationSetting::Manual { place },
            RefreshConfig::default(),
            Language::PortugueseBrazil,
        );
        let pt_br = recv_view(&rx);
        assert_eq!(pt_br.label, "Céu limpo");
        assert!(pt_br.description.contains("Atualizado às"));
        assert_eq!(pt_br.temp_c, Some(28.0));
        worker.shutdown();
    }

    #[test]
    fn fake_mode_serves_weather_and_fixed_city_search_without_network() {
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn_fake(tx);
        worker.configure(
            LocationSetting::Unset,
            RefreshConfig::default(),
            Language::English,
        );
        let view = recv_view(&rx);
        assert_eq!(view.state, IndicatorState::Ok);
        assert_eq!(view.temp_c, Some(28.0));
        assert_eq!(view.place, None, "fake sem IP e sem localização escolhida");
        assert_eq!(view.label, "Clear sky");

        let (reply_tx, reply_rx) = mpsc::channel();
        worker.search("sao".to_string(), reply_tx);
        let results = reply_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("resultado da busca")
            .expect("busca válida");
        assert!(!results.is_empty());
        assert_eq!(results[0].name, "São Paulo");
        assert!(results.len() <= 5);
        assert!(results.iter().all(|p| p.source == PlaceSource::Manual));

        let (reply_tx, reply_rx) = mpsc::channel();
        worker.search("ab".to_string(), reply_tx);
        let error = reply_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("erro da busca")
            .unwrap_err();
        assert!(matches!(error, WeatherError::InvalidInput(_)), "{error:?}");

        let (reply_tx, reply_rx) = mpsc::channel();
        worker.search("zzzzzz".to_string(), reply_tx);
        let empty = reply_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("busca vazia")
            .unwrap();
        assert!(empty.is_empty());
        worker.shutdown();
    }
}
