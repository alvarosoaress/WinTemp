//! Auxiliar opcional de temperatura da CPU (`monitor-cputemp.exe`).
//!
//! Sem argumentos roda como serviço Windows `MonitorDeBarraCpu`. Com `--once`
//! faz uma leitura de diagnóstico e imprime uma linha em stdout:
//! `OK <temp> <fonte>` ou `ERRO <motivo>`, saindo com código diferente de zero
//! quando a leitura não está disponível.

mod pawnio;
mod service;

use std::ffi::OsString;
use std::io::Write;

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => run_service_mode(),
        [arg] if arg.to_str() == Some("--once") => run_once(),
        _ => {
            eprintln!("uso: monitor-cputemp [--once]");
            std::process::exit(2);
        }
    }
}

fn run_service_mode() {
    if let Err(error) = service::start() {
        eprintln!(
            "ERRO: não foi possível conectar ao Gerenciador de Serviços para o serviço {} \
             (execute como serviço do Windows ou use --once): {error}",
            service::SERVICE_NAME
        );
        std::process::exit(1);
    }
}

fn run_once() {
    match pawnio::read_cpu_temp() {
        Ok((temp_c, vendor)) => {
            debug_assert!((1.0..=125.0).contains(&temp_c));
            println!("OK {temp_c:.1} {vendor}");
        }
        Err(error) => {
            println!("ERRO {error}");
            let _ = std::io::stdout().flush();
            std::process::exit(1);
        }
    }
}
