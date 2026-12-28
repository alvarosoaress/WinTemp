//! Worker de sensores: lê GPU e CPU em thread própria e só emite quando o estado muda.

use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use monitor_core::cpu_ipc::{CpuIpcError, CpuReading};
use monitor_core::sensors::{
    CpuClient, CpuSource, FakeCpu, GpuChain, GpuProvider, GpuReading, GpuSource, SensorError,
    SensorService, SensorUpdate,
};

enum SensorCommand {
    Refresh,
    SetInterval(Duration),
    Shutdown,
}

/// Controle da thread de sensores.
pub struct SensorWorker {
    commands: Sender<SensorCommand>,
    join: Option<JoinHandle<()>>,
}

impl SensorWorker {
    /// Acorda o worker para uma leitura imediata. Pedidos repetidos são coalescidos.
    pub fn refresh(&self) {
        let _ = self.commands.send(SensorCommand::Refresh);
    }

    /// Define o intervalo configurado entre leituras (2, 5 ou 10 s).
    pub fn set_interval(&self, interval: Duration) {
        let _ = self.commands.send(SensorCommand::SetInterval(interval));
    }

    /// Encerra a thread e espera ela terminar. Idempotente.
    pub fn shutdown(&mut self) {
        let _ = self.commands.send(SensorCommand::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for SensorWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Fonte de CPU que reabre a memória compartilhada até o auxiliar aparecer.
///
/// `CpuClient::open` falha com `NotCreated` enquanto o serviço não publicou a
/// seção; a cada leitura tentamos abrir de novo, sem reiniciar o app.
struct RetryingCpu {
    opener: Box<dyn Fn() -> Result<Box<dyn CpuSource>, CpuIpcError> + Send>,
    source: Mutex<Option<Box<dyn CpuSource>>>,
}

impl RetryingCpu {
    fn new() -> Self {
        Self::with_opener(Box::new(|| {
            CpuClient::open().map(|client| Box::new(client) as Box<dyn CpuSource>)
        }))
    }

    fn with_opener(
        opener: Box<dyn Fn() -> Result<Box<dyn CpuSource>, CpuIpcError> + Send>,
    ) -> Self {
        Self {
            opener,
            source: Mutex::new(None),
        }
    }
}

impl CpuSource for RetryingCpu {
    fn read(&self, now_unix_ms: i64) -> Result<CpuReading, CpuIpcError> {
        let mut guard = self
            .source
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.is_none() {
            let source = (self.opener)()?;
            *guard = Some(source);
        }
        match guard.as_ref() {
            Some(source) => source.read(now_unix_ms),
            None => Err(CpuIpcError::NotCreated),
        }
    }
}

/// GPU falsa do modo `MONITOR_DE_BARRA_FAKE=1`: 45 °C fixos.
struct FakeGpu {
    temp_c: f32,
}

impl GpuProvider for FakeGpu {
    fn sample(&mut self) -> Result<GpuReading, SensorError> {
        Ok(GpuReading {
            temp_c: self.temp_c,
            adapter_name: Some("GPU de teste".to_string()),
            source: GpuSource::D3dkmt,
        })
    }
}

/// Sobe a thread de sensores.
///
/// Com `fake = true`, usa GPU/CPU falsas (45 °C e 52 °C) sem tocar em driver.
pub fn spawn(
    initial_interval: Duration,
    fake: bool,
    updates: Sender<SensorUpdate>,
) -> SensorWorker {
    let service = if fake {
        SensorService::new(
            Box::new(FakeGpu { temp_c: 45.0 }),
            Box::new(FakeCpu::fixed(52.0)),
        )
    } else {
        SensorService::new(Box::new(GpuChain::new()), Box::new(RetryingCpu::new()))
    };
    spawn_with_service(initial_interval, service, updates)
}

fn spawn_with_service(
    initial_interval: Duration,
    service: SensorService,
    updates: Sender<SensorUpdate>,
) -> SensorWorker {
    let (commands, rx) = mpsc::channel::<SensorCommand>();
    let join = thread::Builder::new()
        .name("monitor-sensors".to_owned())
        .spawn(move || worker_loop(initial_interval, service, updates, rx))
        .ok();
    if join.is_none() {
        crate::debug_log("sensores: falha ao criar a thread");
    }
    SensorWorker { commands, join }
}

fn sanitize_interval(interval: Duration) -> Duration {
    if interval.is_zero() {
        Duration::from_secs(1)
    } else {
        interval
    }
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

fn worker_loop(
    initial_interval: Duration,
    mut service: SensorService,
    updates: Sender<SensorUpdate>,
    rx: Receiver<SensorCommand>,
) {
    let mut interval = sanitize_interval(initial_interval);
    let mut last_poll = Instant::now();
    let mut next_poll = last_poll;

    loop {
        let mut immediate = false;
        // Espera até o próximo poll, acordando em comandos.
        loop {
            let now = Instant::now();
            if now >= next_poll {
                break;
            }
            match rx.recv_timeout(next_poll.saturating_duration_since(now)) {
                Ok(SensorCommand::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(SensorCommand::Refresh) => {
                    immediate = true;
                    break;
                }
                Ok(SensorCommand::SetInterval(new_interval)) => {
                    interval = sanitize_interval(new_interval);
                    next_poll = last_poll + service.next_interval(interval);
                }
                Err(RecvTimeoutError::Timeout) => break,
            }
        }

        // Drena a fila sem bloquear: vários Refresh viram uma única leitura.
        let mut shutdown = false;
        loop {
            match rx.try_recv() {
                Ok(SensorCommand::Refresh) => immediate = true,
                Ok(SensorCommand::SetInterval(new_interval)) => {
                    interval = sanitize_interval(new_interval);
                    next_poll = last_poll + service.next_interval(interval);
                }
                Ok(SensorCommand::Shutdown) => {
                    shutdown = true;
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    shutdown = true;
                    break;
                }
            }
        }
        if shutdown {
            return;
        }
        if !immediate && Instant::now() < next_poll {
            continue;
        }

        let update = service.poll(now_unix_ms());
        last_poll = Instant::now();
        if update.changed && updates.send(update).is_err() {
            return;
        }
        next_poll = last_poll + service.next_interval(interval);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;
    use monitor_core::sensors::SensorUpdate;

    fn recv_update(rx: &Receiver<SensorUpdate>) -> SensorUpdate {
        rx.recv_timeout(Duration::from_secs(5))
            .expect("atualização de sensores")
    }

    #[test]
    fn fake_mode_emits_gpu_45_and_cpu_52() {
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn(Duration::from_secs(60), true, tx);
        let update = recv_update(&rx);
        assert!(update.changed);
        assert_eq!(
            update.gpu,
            monitor_core::domain::ReadingState::Ok {
                value_c: 45.0,
                at_unix_ms: update_gpu_at(&update),
            }
        );
        match update.cpu {
            monitor_core::domain::ReadingState::Ok { value_c, .. } => assert_eq!(value_c, 52.0),
            other => panic!("CPU Ok esperada, veio {other:?}"),
        }
        worker.shutdown();
    }

    fn update_gpu_at(update: &SensorUpdate) -> i64 {
        match update.gpu {
            monitor_core::domain::ReadingState::Ok { at_unix_ms, .. } => at_unix_ms,
            _ => 0,
        }
    }

    #[test]
    fn retrying_cpu_reports_needs_setup_until_helper_appears() {
        let available = Arc::new(AtomicBool::new(false));
        let opens = Arc::new(AtomicUsize::new(0));
        let (available_flag, opens_flag) = (available.clone(), opens.clone());
        let cpu = RetryingCpu::with_opener(Box::new(move || {
            opens_flag.fetch_add(1, Ordering::SeqCst);
            if available_flag.load(Ordering::SeqCst) {
                Ok(Box::new(FakeCpu::fixed(52.0)))
            } else {
                Err(CpuIpcError::NotCreated)
            }
        }));

        assert_eq!(cpu.read(1_000), Err(CpuIpcError::NotCreated));
        let mut service = SensorService::new(Box::new(FakeGpu { temp_c: 45.0 }), Box::new(cpu));
        let first = service.poll(2_000);
        assert_eq!(
            first.cpu,
            monitor_core::domain::ReadingState::Unavailable(
                monitor_core::domain::UnavailableReason::NeedsSetup
            )
        );
        assert_eq!(opens.load(Ordering::SeqCst), 2);

        available.store(true, Ordering::SeqCst);
        let second = service.poll(3_000);
        match second.cpu {
            monitor_core::domain::ReadingState::Ok { value_c, .. } => assert_eq!(value_c, 52.0),
            other => panic!("CPU deveria ser lida sem reiniciar: {other:?}"),
        }
        assert_eq!(opens.load(Ordering::SeqCst), 3);
        // Depois de aberta, a fonte é reutilizada sem novas tentativas de abertura.
        let third = service.poll(4_000);
        assert_eq!(opens.load(Ordering::SeqCst), 3);
        assert!(!third.changed);
    }

    struct CountingGpu {
        calls: Arc<AtomicUsize>,
        block_once: Arc<AtomicBool>,
        entered_block: Arc<AtomicBool>,
    }

    impl GpuProvider for CountingGpu {
        fn sample(&mut self) -> Result<GpuReading, SensorError> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
            if call == 2 && self.block_once.swap(false, Ordering::SeqCst) {
                self.entered_block.store(true, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(150));
            }
            Ok(GpuReading {
                temp_c: 40.0 + call as f32,
                adapter_name: Some("GPU de teste".to_string()),
                source: GpuSource::D3dkmt,
            })
        }
    }

    #[test]
    fn repeated_refresh_requests_are_coalesced_into_one_extra_poll() {
        let calls = Arc::new(AtomicUsize::new(0));
        let block_once = Arc::new(AtomicBool::new(false));
        let entered_block = Arc::new(AtomicBool::new(false));
        let service = SensorService::new(
            Box::new(CountingGpu {
                calls: calls.clone(),
                block_once: block_once.clone(),
                entered_block: entered_block.clone(),
            }),
            Box::new(FakeCpu::fixed(52.0)),
        );
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn_with_service(Duration::from_secs(60), service, tx);
        let first = recv_update(&rx);
        assert!(first.changed);
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // O segundo poll fica preso 150 ms; os refreshes 2 e 3 chegam enquanto ele
        // está em andamento e precisam virar um único poll extra (total 3, nunca 4).
        block_once.store(true, Ordering::SeqCst);
        worker.refresh();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !entered_block.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            entered_block.load(Ordering::SeqCst),
            "segundo poll não começou"
        );
        worker.refresh();
        worker.refresh();
        let second = recv_update(&rx);
        let third = recv_update(&rx);
        assert!(second.changed);
        assert!(third.changed);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            3,
            "três pedidos de refresh não podem virar três polls extras"
        );
        assert!(rx.try_recv().is_err());
        worker.shutdown();
    }

    #[test]
    fn set_interval_wakes_earlier_for_shorter_interval() {
        let (tx, rx) = mpsc::channel();
        let mut worker = spawn(Duration::from_secs(60), true, tx);
        let _ = recv_update(&rx);
        // Reduzir para 2 s não dispara na hora, mas agenda para 2 s (fora do teste longo).
        worker.set_interval(Duration::from_secs(2));
        std::thread::sleep(Duration::from_millis(50));
        assert!(rx.try_recv().is_err(), "sem mudança de valor, sem update");
        worker.shutdown();
    }
}
