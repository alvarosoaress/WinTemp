//! Thread de persistência: única responsável por gravar `config.json`.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, SendError, Sender};
use std::thread::{self, JoinHandle};

use monitor_core::config::Config;
use monitor_core::config_store::{ConfigStore, StoreError};

enum PersistCommand {
    Save {
        config: Box<Config>,
        reply: Sender<Result<(), StoreError>>,
    },
    Shutdown,
}

/// Controle da thread de persistência.
pub struct PersistenceWorker {
    commands: Sender<PersistCommand>,
    join: Option<JoinHandle<()>>,
}

impl PersistenceWorker {
    /// Enfileira uma gravação; o resultado chega por `reply`.
    pub fn save(&self, config: Config, reply: Sender<Result<(), StoreError>>) {
        match self.commands.send(PersistCommand::Save {
            config: Box::new(config),
            reply,
        }) {
            Ok(()) => {}
            Err(SendError(PersistCommand::Save { reply, .. })) => {
                // A thread já encerrou: quem chamou ainda precisa receber uma resposta.
                let _ = reply.send(Err(broken_pipe_error()));
            }
            Err(_) => {}
        }
    }

    /// Encerra a thread e espera ela terminar. Idempotente.
    pub fn shutdown(&mut self) {
        let _ = self.commands.send(PersistCommand::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for PersistenceWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn broken_pipe_error() -> StoreError {
    StoreError::Io(io::Error::new(
        io::ErrorKind::BrokenPipe,
        "thread de persistência encerrada",
    ))
}

/// Sobe a thread de persistência para `config_dir`.
pub fn spawn(config_dir: PathBuf) -> PersistenceWorker {
    let (commands, rx) = mpsc::channel::<PersistCommand>();
    let join = thread::Builder::new()
        .name("monitor-persistence".to_owned())
        .spawn(move || worker_loop(config_dir, rx))
        .ok();
    if join.is_none() {
        crate::debug_log("persistência: falha ao criar a thread");
    }
    PersistenceWorker { commands, join }
}

fn worker_loop(config_dir: PathBuf, rx: mpsc::Receiver<PersistCommand>) {
    let store = ConfigStore::new(config_dir);
    while let Ok(command) = rx.recv() {
        match command {
            PersistCommand::Save { config, reply } => {
                let result = store.save(&config);
                let _ = reply.send(result);
            }
            PersistCommand::Shutdown => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::*;
    use monitor_core::config::Theme;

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
                "monitor-app-persist-{tag}-{}-{n}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &PathBuf {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn save_and_wait(worker: &PersistenceWorker, config: Config) -> Result<(), StoreError> {
        let (tx, rx) = mpsc::channel();
        worker.save(config, tx);
        rx.recv_timeout(Duration::from_secs(5))
            .expect("resposta da thread de persistência")
    }

    #[test]
    fn saves_config_and_shuts_down() {
        let dir = TempDir::new("ok");
        let mut worker = spawn(dir.path().clone());
        let config = Config {
            theme: Theme::Dark,
            ..Config::default()
        };
        assert!(save_and_wait(&worker, config.clone()).is_ok());
        assert!(dir.path().join("config.json").exists());

        let loaded = ConfigStore::new(dir.path().clone()).load();
        assert_eq!(loaded.config, config);

        worker.shutdown();
        assert!(worker.commands.send(PersistCommand::Shutdown).is_err());
    }

    #[test]
    fn failed_save_returns_error_and_keeps_previous_file() {
        let dir = TempDir::new("fail");
        let mut worker = spawn(dir.path().clone());
        let first = Config {
            theme: Theme::Dark,
            ..Config::default()
        };
        assert!(save_and_wait(&worker, first.clone()).is_ok());

        // Um diretório no lugar do .tmp força falha de E/S antes da troca.
        let blocker = dir.path().join("config.json.tmp");
        fs::create_dir(&blocker).unwrap();
        let second = Config {
            theme: Theme::Light,
            ..Config::default()
        };
        let error = save_and_wait(&worker, second.clone()).unwrap_err();
        assert!(matches!(error, StoreError::Io(_)), "{error:?}");
        assert_eq!(
            ConfigStore::new(dir.path().clone()).load().config,
            first,
            "falha mantém o config anterior em disco"
        );

        fs::remove_dir(&blocker).unwrap();
        assert!(save_and_wait(&worker, second.clone()).is_ok());
        assert_eq!(ConfigStore::new(dir.path().clone()).load().config, second);
        worker.shutdown();
    }

    #[test]
    fn save_after_shutdown_reports_error_to_caller() {
        let dir = TempDir::new("closed");
        let mut worker = spawn(dir.path().clone());
        worker.shutdown();
        let error = save_and_wait(&worker, Config::default()).unwrap_err();
        assert!(matches!(error, StoreError::Io(_)), "{error:?}");
    }
}
