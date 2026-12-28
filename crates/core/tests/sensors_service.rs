//! Testes do serviço de sensores e do cliente de CPU.
//!
//! O serviço é exercitado com provedores falsos, sem GPU nem auxiliar reais.
//! O cliente de CPU é exercitado contra uma seção de memória compartilhada
//! real criada no namespace `Local\` com nome único por teste.

use std::collections::VecDeque;
use std::time::Duration;

use monitor_core::cpu_ipc::{CpuIpcError, CpuReading};
use monitor_core::domain::{ReadingState, UnavailableReason};
use monitor_core::sensors::{
    CpuClient, CpuSource, FakeCpu, GpuProvider, GpuReading, GpuSource, SensorError, SensorService,
};

fn gpu_ok(temp_c: f32, adapter: &str, source: GpuSource) -> Result<GpuReading, SensorError> {
    Ok(GpuReading {
        temp_c,
        adapter_name: Some(adapter.to_string()),
        source,
    })
}

fn cpu_ok(temp_c: f32, at_unix_ms: i64) -> Result<CpuReading, CpuIpcError> {
    Ok(CpuReading { temp_c, at_unix_ms })
}

/// GPU falsa que repete o último resultado do roteiro quando ele acaba.
struct ScriptedGpu {
    pending: VecDeque<Result<GpuReading, SensorError>>,
    last: Result<GpuReading, SensorError>,
}

impl ScriptedGpu {
    fn new(results: Vec<Result<GpuReading, SensorError>>) -> Self {
        Self {
            pending: results.into_iter().collect(),
            last: Err(SensorError::Unavailable),
        }
    }
}

impl GpuProvider for ScriptedGpu {
    fn sample(&mut self) -> Result<GpuReading, SensorError> {
        if let Some(next) = self.pending.pop_front() {
            if self.pending.is_empty() {
                self.last = next.clone();
            }
            next
        } else {
            self.last.clone()
        }
    }
}

fn service_with(
    gpu: Vec<Result<GpuReading, SensorError>>,
    cpu: Vec<Result<CpuReading, CpuIpcError>>,
) -> SensorService {
    SensorService::new(Box::new(ScriptedGpu::new(gpu)), Box::new(FakeCpu::new(cpu)))
}

#[test]
fn sensors_sources_and_service_are_send() {
    fn assert_send<T: Send>() {}
    fn assert_cpu_source<T: CpuSource + Send>() {}
    assert_send::<SensorService>();
    assert_cpu_source::<FakeCpu>();
    assert_cpu_source::<CpuClient>();
}

#[test]
fn sensors_service_emits_first_poll_and_deduplicates_equal_poll() {
    let mut service = service_with(
        vec![
            gpu_ok(45.0, "GPU Teste", GpuSource::D3dkmt),
            gpu_ok(45.0, "GPU Teste", GpuSource::D3dkmt),
        ],
        // A segunda leitura tem o mesmo valor com outro horário do auxiliar.
        vec![cpu_ok(52.0, 1_000), cpu_ok(52.0, 5_000)],
    );

    let first = service.poll(1_000);
    assert!(first.changed);
    assert_eq!(
        first.gpu,
        ReadingState::Ok {
            value_c: 45.0,
            at_unix_ms: 1_000,
        }
    );
    assert_eq!(first.gpu_adapter.as_deref(), Some("GPU Teste"));
    assert_eq!(first.gpu_source, Some(GpuSource::D3dkmt));
    assert_eq!(
        first.cpu,
        ReadingState::Ok {
            value_c: 52.0,
            at_unix_ms: 1_000,
        }
    );

    let second = service.poll(6_000);
    assert!(!second.changed, "valor e estado iguais não geram evento");
    assert_eq!(second.gpu, first.gpu);
    assert_eq!(second.gpu_adapter, first.gpu_adapter);
    assert_eq!(second.gpu_source, first.gpu_source);
    assert_eq!(second.cpu, first.cpu);
}

#[test]
fn sensors_service_gpu_failure_goes_stale_then_unavailable_and_recovers() {
    let mut service = service_with(
        vec![
            gpu_ok(45.0, "GPU Teste", GpuSource::D3dkmt),
            Err(SensorError::Unavailable),
            Err(SensorError::Unavailable),
            gpu_ok(46.0, "GPU Teste", GpuSource::D3dkmt),
        ],
        vec![cpu_ok(52.0, 1_000)],
    );

    let ok = service.poll(1_000);
    assert!(ok.changed);
    assert_eq!(
        ok.gpu,
        ReadingState::Ok {
            value_c: 45.0,
            at_unix_ms: 1_000,
        }
    );

    let stale = service.poll(6_000);
    assert!(stale.changed);
    assert_eq!(
        stale.gpu,
        ReadingState::Stale {
            value_c: 45.0,
            at_unix_ms: 1_000,
        }
    );
    assert_eq!(stale.gpu_adapter.as_deref(), Some("GPU Teste"));
    assert_eq!(stale.gpu_source, Some(GpuSource::D3dkmt));
    assert_eq!(stale.cpu, ok.cpu);

    let unavailable = service.poll(11_000);
    assert!(unavailable.changed);
    assert_eq!(
        unavailable.gpu,
        ReadingState::Unavailable(UnavailableReason::NoReading)
    );
    assert_eq!(
        unavailable.gpu_adapter.as_deref(),
        Some("GPU Teste"),
        "metadados do último adaptador bom continuam disponíveis"
    );
    assert_eq!(unavailable.cpu, ok.cpu);

    let recovered = service.poll(16_000);
    assert!(recovered.changed);
    assert_eq!(
        recovered.gpu,
        ReadingState::Ok {
            value_c: 46.0,
            at_unix_ms: 16_000,
        }
    );
    assert_eq!(recovered.gpu_source, Some(GpuSource::D3dkmt));
}

#[test]
fn sensors_service_gpu_initial_failure_goes_straight_to_unavailable() {
    let mut service = service_with(
        vec![Err(SensorError::Unavailable)],
        vec![cpu_ok(52.0, 1_000)],
    );

    let first = service.poll(1_000);
    assert!(first.changed);
    assert_eq!(
        first.gpu,
        ReadingState::Unavailable(UnavailableReason::NoReading),
        "sem leitura boa anterior não existe Stale"
    );
    assert_eq!(first.gpu_adapter, None);
    assert_eq!(first.gpu_source, None);

    let second = service.poll(6_000);
    assert!(!second.changed);
    assert_eq!(second.gpu, first.gpu);
}

#[test]
fn sensors_service_gpu_not_supported_maps_to_unsupported_hardware() {
    let mut service = service_with(
        vec![Err(SensorError::NotSupported)],
        vec![cpu_ok(52.0, 1_000)],
    );

    let update = service.poll(1_000);
    assert!(update.changed);
    assert_eq!(
        update.gpu,
        ReadingState::Unavailable(UnavailableReason::UnsupportedHardware)
    );
}

#[test]
fn sensors_service_gpu_driver_and_io_errors_map_to_no_reading() {
    for error in [
        SensorError::Driver("d3dkmt indisponível".to_string()),
        SensorError::Io("consulta falhou".to_string()),
    ] {
        let mut service = service_with(vec![Err(error)], vec![cpu_ok(52.0, 1_000)]);
        let update = service.poll(1_000);
        assert_eq!(
            update.gpu,
            ReadingState::Unavailable(UnavailableReason::NoReading)
        );
    }
}

#[test]
fn sensors_service_gpu_rejects_implausible_reading_as_failure() {
    let mut service = service_with(
        vec![
            gpu_ok(0.0, "GPU Teste", GpuSource::D3dkmt),
            gpu_ok(45.0, "GPU Teste", GpuSource::D3dkmt),
        ],
        vec![cpu_ok(52.0, 1_000)],
    );

    let first = service.poll(1_000);
    assert_eq!(
        first.gpu,
        ReadingState::Unavailable(UnavailableReason::NoReading),
        "0 °C nunca vira leitura"
    );
    let second = service.poll(6_000);
    assert_eq!(
        second.gpu,
        ReadingState::Ok {
            value_c: 45.0,
            at_unix_ms: 6_000,
        }
    );
}

#[test]
fn sensors_service_cpu_errors_map_to_unavailable_reasons() {
    let cases = [
        (CpuIpcError::NotCreated, UnavailableReason::NeedsSetup),
        (CpuIpcError::DriverMissing, UnavailableReason::DriverMissing),
        (
            CpuIpcError::UnsupportedCpu,
            UnavailableReason::UnsupportedHardware,
        ),
        (CpuIpcError::ReadError, UnavailableReason::NoReading),
        (CpuIpcError::Stale, UnavailableReason::NoReading),
        (CpuIpcError::Torn, UnavailableReason::NoReading),
        (CpuIpcError::BadMagic, UnavailableReason::NoReading),
        (CpuIpcError::BadVersion, UnavailableReason::NoReading),
    ];

    for (error, expected) in cases {
        let mut service = service_with(
            vec![gpu_ok(45.0, "GPU Teste", GpuSource::D3dkmt)],
            vec![Err(error)],
        );
        let update = service.poll(1_000);
        assert!(update.changed, "{error:?}");
        assert_eq!(
            update.cpu,
            ReadingState::Unavailable(expected),
            "erro {error:?}"
        );
    }
}

#[test]
fn sensors_service_cpu_initial_failure_goes_straight_to_unavailable() {
    let mut service = service_with(
        vec![gpu_ok(45.0, "GPU Teste", GpuSource::D3dkmt)],
        vec![Err(CpuIpcError::NotCreated)],
    );

    let first = service.poll(1_000);
    assert!(first.changed);
    assert_eq!(
        first.cpu,
        ReadingState::Unavailable(UnavailableReason::NeedsSetup)
    );
}

#[test]
fn sensors_service_cpu_transient_failure_keeps_last_value_as_stale_and_recovers() {
    let mut service = service_with(
        vec![gpu_ok(45.0, "GPU Teste", GpuSource::D3dkmt)],
        vec![
            cpu_ok(52.0, 1_000),
            Err(CpuIpcError::ReadError),
            Err(CpuIpcError::Stale),
            cpu_ok(53.0, 4_000),
        ],
    );

    let ok = service.poll(1_000);
    assert_eq!(
        ok.cpu,
        ReadingState::Ok {
            value_c: 52.0,
            at_unix_ms: 1_000,
        }
    );

    let stale = service.poll(6_000);
    assert!(stale.changed);
    assert_eq!(
        stale.cpu,
        ReadingState::Stale {
            value_c: 52.0,
            at_unix_ms: 1_000,
        }
    );
    assert_eq!(
        stale.gpu,
        ReadingState::Ok {
            value_c: 45.0,
            at_unix_ms: 6_000,
        },
        "GPU continuou em 45 °C no poll que emitiu a mudança da CPU"
    );

    let unavailable = service.poll(11_000);
    assert!(unavailable.changed);
    assert_eq!(
        unavailable.cpu,
        ReadingState::Unavailable(UnavailableReason::NoReading)
    );

    let recovered = service.poll(16_000);
    assert!(recovered.changed);
    assert_eq!(
        recovered.cpu,
        ReadingState::Ok {
            value_c: 53.0,
            at_unix_ms: 4_000,
        }
    );
}

#[test]
fn sensors_service_fixed_fake_cpu_uses_poll_time() {
    let mut service = SensorService::new(
        Box::new(ScriptedGpu::new(vec![gpu_ok(
            45.0,
            "GPU Teste",
            GpuSource::D3dkmt,
        )])),
        Box::new(FakeCpu::fixed(52.0)),
    );

    let update = service.poll(7_000);
    assert_eq!(
        update.cpu,
        ReadingState::Ok {
            value_c: 52.0,
            at_unix_ms: 7_000,
        }
    );
}

#[test]
fn sensors_service_cpu_accepts_inclusive_10_to_110_celsius() {
    for temp_c in [10.0_f32, 110.0_f32] {
        let mut service = service_with(
            vec![gpu_ok(45.0, "GPU Teste", GpuSource::D3dkmt)],
            vec![cpu_ok(temp_c, 1_000)],
        );
        let update = service.poll(1_000);
        assert!(update.changed);
        assert_eq!(
            update.cpu,
            ReadingState::Ok {
                value_c: temp_c,
                at_unix_ms: 1_000,
            },
            "{temp_c} °C é o limite inclusivo do sensor"
        );
    }
}

#[test]
fn sensors_service_cpu_rejects_out_of_range_values_as_bad_reading() {
    // Inclui os limites do auxiliar (1,0 e 125,0 °C): fora da faixa do sensor
    // eles precisam virar falha, nunca leitura.
    for temp_c in [1.0_f32, 9.9, 110.1, 125.0] {
        let mut service = service_with(
            vec![gpu_ok(45.0, "GPU Teste", GpuSource::D3dkmt)],
            vec![
                cpu_ok(52.0, 1_000),
                cpu_ok(temp_c, 2_000),
                cpu_ok(temp_c, 3_000),
            ],
        );
        let ok = service.poll(1_000);
        assert_eq!(
            ok.cpu,
            ReadingState::Ok {
                value_c: 52.0,
                at_unix_ms: 1_000,
            },
            "{temp_c} °C"
        );

        // Valor fora da faixa conta como falha: primeiro Stale, depois Unavailable.
        let stale = service.poll(6_000);
        assert!(stale.changed, "{temp_c} °C");
        assert_eq!(
            stale.cpu,
            ReadingState::Stale {
                value_c: 52.0,
                at_unix_ms: 1_000,
            },
            "{temp_c} °C não pode virar Ok"
        );

        let unavailable = service.poll(11_000);
        assert!(unavailable.changed, "{temp_c} °C");
        assert_eq!(
            unavailable.cpu,
            ReadingState::Unavailable(UnavailableReason::NoReading),
            "{temp_c} °C"
        );
    }
}

#[test]
fn sensors_service_dedupes_identical_unavailable_updates() {
    let mut service = service_with(
        vec![Err(SensorError::NotSupported)],
        vec![Err(CpuIpcError::NotCreated)],
    );

    let first = service.poll(1_000);
    assert!(first.changed);
    assert_eq!(
        first.gpu,
        ReadingState::Unavailable(UnavailableReason::UnsupportedHardware)
    );
    assert_eq!(
        first.cpu,
        ReadingState::Unavailable(UnavailableReason::NeedsSetup)
    );

    let second = service.poll(6_000);
    assert!(!second.changed);
    assert_eq!(second.gpu, first.gpu);
    assert_eq!(second.cpu, first.cpu);
}

#[test]
fn sensors_service_records_change_when_only_adapter_or_source_changes() {
    let mut service = service_with(
        vec![
            gpu_ok(45.0, "GPU D3DKMT", GpuSource::D3dkmt),
            gpu_ok(45.0, "GPU NVML", GpuSource::Nvml),
        ],
        vec![cpu_ok(52.0, 1_000)],
    );

    let first = service.poll(1_000);
    assert_eq!(first.gpu_adapter.as_deref(), Some("GPU D3DKMT"));
    assert_eq!(first.gpu_source, Some(GpuSource::D3dkmt));

    let second = service.poll(6_000);
    assert!(second.changed);
    assert_eq!(second.gpu_adapter.as_deref(), Some("GPU NVML"));
    assert_eq!(second.gpu_source, Some(GpuSource::Nvml));
    assert_eq!(
        second.gpu,
        ReadingState::Ok {
            value_c: 45.0,
            at_unix_ms: 6_000,
        }
    );
}

#[test]
fn sensors_service_next_interval_backs_off_and_resets_on_success() {
    let mut service = service_with(
        vec![
            gpu_ok(45.0, "GPU Teste", GpuSource::D3dkmt),
            Err(SensorError::Unavailable),
            Err(SensorError::Unavailable),
            Err(SensorError::Unavailable),
            Err(SensorError::Unavailable),
            gpu_ok(46.0, "GPU Teste", GpuSource::D3dkmt),
        ],
        vec![cpu_ok(52.0, 1_000)],
    );
    let configured = Duration::from_secs(5);

    service.poll(1_000);
    assert_eq!(service.next_interval(configured), Duration::from_secs(5));

    service.poll(6_000); // 1 falha
    assert_eq!(service.next_interval(configured), Duration::from_secs(5));
    assert_eq!(
        service.next_interval(Duration::from_secs(2)),
        Duration::from_secs(5)
    );
    assert_eq!(
        service.next_interval(Duration::from_secs(10)),
        Duration::from_secs(10)
    );

    service.poll(11_000); // 2 falhas
    assert_eq!(service.next_interval(configured), Duration::from_secs(15));

    service.poll(26_000); // 3 falhas
    assert_eq!(service.next_interval(configured), Duration::from_secs(60));

    service.poll(86_000); // 4 falhas
    assert_eq!(service.next_interval(configured), Duration::from_secs(60));
    assert_eq!(
        service.next_interval(Duration::from_secs(90)),
        Duration::from_secs(60),
        "backoff limitado a 60 s"
    );

    service.poll(146_000); // sucesso
    assert_eq!(service.next_interval(configured), Duration::from_secs(5));
}

#[test]
fn sensors_service_next_interval_uses_worst_sensor_failure_count() {
    let mut service = service_with(
        vec![gpu_ok(45.0, "GPU Teste", GpuSource::D3dkmt)],
        vec![
            cpu_ok(52.0, 1_000),
            Err(CpuIpcError::ReadError),
            Err(CpuIpcError::ReadError),
        ],
    );
    let configured = Duration::from_secs(2);

    service.poll(1_000);
    assert_eq!(service.next_interval(configured), Duration::from_secs(2));
    service.poll(3_000);
    assert_eq!(service.next_interval(configured), Duration::from_secs(5));
    service.poll(8_000);
    assert_eq!(service.next_interval(configured), Duration::from_secs(15));
}

#[cfg(windows)]
mod cpu_client_real {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicU32, Ordering};

    use monitor_core::cpu_ipc::{CpuStatus, SHARED_BYTES, publish_reading, publish_status};
    use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
        PAGE_READWRITE, UnmapViewOfFile,
    };
    use windows::core::PCWSTR;

    static NEXT_ID: AtomicU32 = AtomicU32::new(0);

    fn unique_name(tag: &str) -> String {
        let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
        format!(
            "Local\\MonitorDeBarraCpuClient_{tag}_{}_{id}",
            std::process::id()
        )
    }

    /// Seção de memória compartilhada real no namespace `Local\`.
    struct TestSection {
        mapping: HANDLE,
        view: MEMORY_MAPPED_VIEW_ADDRESS,
    }

    impl TestSection {
        fn create(name: &str) -> Self {
            let wide: Vec<u16> = OsStr::new(name)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let mapping = unsafe {
                CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    None,
                    PAGE_READWRITE,
                    0,
                    SHARED_BYTES as u32,
                    PCWSTR(wide.as_ptr()),
                )
            }
            .expect("criar seção de teste");
            let view = unsafe { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, SHARED_BYTES) };
            assert!(!view.Value.is_null(), "mapear seção de teste");
            Self { mapping, view }
        }

        fn bytes_mut(&mut self) -> &mut [u8] {
            // SAFETY: a view cobre SHARED_BYTES e continua mapeada até o Drop.
            unsafe { std::slice::from_raw_parts_mut(self.view.Value.cast::<u8>(), SHARED_BYTES) }
        }
    }

    impl Drop for TestSection {
        fn drop(&mut self) {
            unsafe {
                let _ = UnmapViewOfFile(self.view);
                let _ = CloseHandle(self.mapping);
            }
        }
    }

    #[test]
    fn sensors_cpu_client_reads_real_shared_memory_and_rejects_stale() {
        let name = unique_name("Read");
        let mut section = TestSection::create(&name);
        publish_reading(section.bytes_mut(), 525, 1_000_000);

        let client = CpuClient::open_named(&name).expect("abrir seção");
        let reading = client.read(1_001_000).expect("leitura válida");
        assert_eq!(
            reading,
            CpuReading {
                temp_c: 52.5,
                at_unix_ms: 1_000_000,
            }
        );
        assert_eq!(client.read(1_015_000).expect("idade no limite"), reading);
        assert_eq!(client.read(1_015_001), Err(CpuIpcError::Stale));

        drop(client);
        drop(section);
        assert_eq!(
            CpuClient::open_named(&name).err(),
            Some(CpuIpcError::NotCreated),
            "sem o criador a seção some"
        );
    }

    #[test]
    fn sensors_cpu_client_missing_section_is_not_created() {
        let name = unique_name("Missing");
        assert_eq!(
            CpuClient::open_named(&name).err(),
            Some(CpuIpcError::NotCreated)
        );
    }

    #[test]
    fn sensors_cpu_client_maps_published_helper_statuses() {
        let cases = [
            (CpuStatus::DriverMissing, CpuIpcError::DriverMissing),
            (CpuStatus::UnsupportedCpu, CpuIpcError::UnsupportedCpu),
            (CpuStatus::ReadError, CpuIpcError::ReadError),
        ];
        for (status, expected) in cases {
            let name = unique_name("Status");
            let mut section = TestSection::create(&name);
            publish_reading(section.bytes_mut(), 525, 1_000_000);
            publish_status(section.bytes_mut(), status, 1_000_000);

            let client = CpuClient::open_named(&name).expect("abrir seção");
            assert_eq!(client.read(1_001_000), Err(expected), "status {status:?}");
        }
    }

    #[test]
    fn sensors_cpu_client_rejects_bad_version_magic_and_torn_reading() {
        // Versão errada (offset 4).
        let name = unique_name("BadVersion");
        let mut section = TestSection::create(&name);
        publish_reading(section.bytes_mut(), 525, 1_000_000);
        section.bytes_mut()[4..8].copy_from_slice(&2u32.to_le_bytes());
        let client = CpuClient::open_named(&name).expect("abrir seção");
        assert_eq!(client.read(1_001_000), Err(CpuIpcError::BadVersion));
        drop(client);
        drop(section);

        // Magia errada (offset 0).
        let name = unique_name("BadMagic");
        let mut section = TestSection::create(&name);
        publish_reading(section.bytes_mut(), 525, 1_000_000);
        section.bytes_mut()[0..4].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        let client = CpuClient::open_named(&name).expect("abrir seção");
        assert_eq!(client.read(1_001_000), Err(CpuIpcError::BadMagic));
        drop(client);
        drop(section);

        // Sequência ímpar (offset 8): leitura rasgada.
        let name = unique_name("Torn");
        let mut section = TestSection::create(&name);
        publish_reading(section.bytes_mut(), 525, 1_000_000);
        let bytes = section.bytes_mut();
        let seq = u32::from_le_bytes(bytes[8..12].try_into().expect("4 bytes"));
        assert_eq!(seq & 1, 0, "publicação termina com sequência par");
        bytes[8..12].copy_from_slice(&(seq | 1).to_le_bytes());
        let client = CpuClient::open_named(&name).expect("abrir seção");
        assert_eq!(client.read(1_001_000), Err(CpuIpcError::Torn));
    }

    #[test]
    fn sensors_cpu_client_keeps_helper_range_but_service_rejects_outside_10_to_110() {
        for (raw_x10, temp_c) in [(10_i32, 1.0_f32), (1250, 125.0)] {
            let name = unique_name("HelperRange");
            let mut section = TestSection::create(&name);
            publish_reading(section.bytes_mut(), raw_x10, 1_000_000);
            let client = CpuClient::open_named(&name).expect("abrir seção");
            assert_eq!(
                client.read(1_001_000),
                Ok(CpuReading {
                    temp_c,
                    at_unix_ms: 1_000_000,
                }),
                "decode_shared mantém a faixa do auxiliar (1–125 °C)"
            );

            let mut service = SensorService::new(
                Box::new(ScriptedGpu::new(vec![gpu_ok(
                    45.0,
                    "GPU Teste",
                    GpuSource::D3dkmt,
                )])),
                Box::new(client),
            );
            let update = service.poll(1_001_000);
            assert_eq!(
                update.cpu,
                ReadingState::Unavailable(UnavailableReason::NoReading),
                "{temp_c} °C está fora da faixa do sensor (10–110 °C)"
            );
        }
    }

    #[test]
    fn sensors_service_reads_real_cpu_client() {
        let name = unique_name("Service");
        let mut section = TestSection::create(&name);
        publish_reading(section.bytes_mut(), 520, 1_000_000);
        let client = CpuClient::open_named(&name).expect("abrir seção");

        let mut service = SensorService::new(
            Box::new(ScriptedGpu::new(vec![gpu_ok(
                45.0,
                "GPU Teste",
                GpuSource::D3dkmt,
            )])),
            Box::new(client),
        );

        let update = service.poll(1_001_000);
        assert!(update.changed);
        assert_eq!(
            update.gpu,
            ReadingState::Ok {
                value_c: 45.0,
                at_unix_ms: 1_001_000,
            }
        );
        assert_eq!(
            update.cpu,
            ReadingState::Ok {
                value_c: 52.0,
                at_unix_ms: 1_000_000,
            }
        );
    }
}
