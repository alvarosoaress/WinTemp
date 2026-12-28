//! Ícones vetoriais 16×16 DIP da faixa, definidos como primitivas puras.
//!
//! `strip_view` posiciona; `d2d` converte estas primitivas em `ID2D1PathGeometry`.
//! Nada de emoji: todos os ícones são traçados geométricos dentro da caixa 16×16.

use monitor_core::domain::{IconKind, WeatherIcon};

/// Lado da caixa dos ícones, em DIP.
pub const ICON_BOX: f32 = 16.0;

/// Primitiva vetorial em coordenadas 16×16 DIP (origem no canto superior esquerdo).
#[derive(Debug, Clone, PartialEq)]
pub enum IconPrimitive {
    /// Segmento de reta aberto.
    Line {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
    },
    /// Círculo, preenchido ou contornado.
    Circle {
        center: (f32, f32),
        radius: f32,
        filled: bool,
        width: f32,
    },
    /// Retângulo arredondado, preenchido ou contornado.
    RoundedRect {
        rect: (f32, f32, f32, f32),
        radius: f32,
        filled: bool,
        width: f32,
    },
    /// Polilinha aberta ou polígono fechado; pode ser preenchido ou contornado.
    Path {
        points: Vec<(f32, f32)>,
        closed: bool,
        filled: bool,
        width: f32,
    },
}

/// Todos os ícones desenháveis, em ordem estável.
pub fn all_icons() -> Vec<IconKind> {
    let mut icons = vec![
        IconKind::Gpu,
        IconKind::GpuFan,
        IconKind::Cpu,
        IconKind::CpuCircuit,
        IconKind::Thermometer,
    ];
    for weather in [
        WeatherIcon::ClearDay,
        WeatherIcon::ClearNight,
        WeatherIcon::PartlyCloudyDay,
        WeatherIcon::PartlyCloudyNight,
        WeatherIcon::Cloudy,
        WeatherIcon::Fog,
        WeatherIcon::Drizzle,
        WeatherIcon::Rain,
        WeatherIcon::FreezingRain,
        WeatherIcon::Snow,
        WeatherIcon::Thunderstorm,
        WeatherIcon::ThunderstormHail,
        WeatherIcon::Unknown,
    ] {
        icons.push(IconKind::Weather(weather));
    }
    icons
}

/// Primitivas do ícone na caixa 16×16 DIP.
pub fn primitives(icon: IconKind) -> Vec<IconPrimitive> {
    match icon {
        IconKind::Gpu => gpu_icon(),
        IconKind::GpuFan => gpu_fan_icon(),
        IconKind::Cpu => cpu_icon(),
        IconKind::CpuCircuit => cpu_circuit_icon(),
        IconKind::Thermometer => thermometer_icon(),
        IconKind::Weather(weather) => weather_icon(weather),
        IconKind::None => Vec::new(),
    }
}

fn line(from: (f32, f32), to: (f32, f32), width: f32) -> IconPrimitive {
    IconPrimitive::Line { from, to, width }
}

fn circle(center: (f32, f32), radius: f32, filled: bool, width: f32) -> IconPrimitive {
    IconPrimitive::Circle {
        center,
        radius,
        filled,
        width,
    }
}

fn rounded_rect(
    rect: (f32, f32, f32, f32),
    radius: f32,
    filled: bool,
    width: f32,
) -> IconPrimitive {
    IconPrimitive::RoundedRect {
        rect,
        radius,
        filled,
        width,
    }
}

fn path(points: Vec<(f32, f32)>, closed: bool, filled: bool, width: f32) -> IconPrimitive {
    IconPrimitive::Path {
        points,
        closed,
        filled,
        width,
    }
}

fn gpu_icon() -> Vec<IconPrimitive> {
    vec![
        rounded_rect((1.5, 3.5, 14.5, 12.5), 1.5, false, 1.4),
        circle((8.0, 8.0), 2.3, false, 1.2),
        circle((8.0, 8.0), 0.8, true, 0.0),
        // Conector da placa.
        line((4.0, 12.5), (4.0, 14.5), 1.3),
        line((12.0, 12.5), (12.0, 14.5), 1.3),
    ]
}

fn gpu_fan_icon() -> Vec<IconPrimitive> {
    let mut shapes = vec![
        circle((8.0, 8.0), 5.8, false, 1.4),
        circle((8.0, 8.0), 1.35, true, 0.0),
    ];
    let blade = [(8.0, 7.4), (6.2, 5.4), (7.4, 2.8), (9.6, 3.6), (9.0, 5.8)];
    for turn in 0..4 {
        let mut points = blade.to_vec();
        for _ in 0..turn {
            points = points.into_iter().map(|(x, y)| (16.0 - y, x)).collect();
        }
        shapes.push(path(points, true, true, 0.0));
    }
    shapes
}

fn cpu_circuit_icon() -> Vec<IconPrimitive> {
    vec![
        rounded_rect((5.2, 5.2, 10.8, 10.8), 1.2, false, 1.4),
        circle((8.0, 8.0), 1.3, true, 0.0),
        line((5.2, 5.2), (3.3, 3.3), 1.2),
        line((10.8, 5.2), (12.7, 3.3), 1.2),
        line((5.2, 10.8), (3.3, 12.7), 1.2),
        line((10.8, 10.8), (12.7, 12.7), 1.2),
        circle((2.5, 2.5), 1.2, false, 1.2),
        circle((13.5, 2.5), 1.2, false, 1.2),
        circle((2.5, 13.5), 1.2, false, 1.2),
        circle((13.5, 13.5), 1.2, false, 1.2),
    ]
}

/// Termômetro na caixa 16×16 (também usado pelo ícone único da bandeja).
pub fn thermometer_icon() -> Vec<IconPrimitive> {
    vec![
        rounded_rect((6.0, 1.2, 10.0, 11.6), 2.0, false, 1.6),
        circle((8.0, 12.2), 2.9, true, 0.0),
        line((8.0, 6.0), (8.0, 11.0), 1.4),
    ]
}

fn cpu_icon() -> Vec<IconPrimitive> {
    let mut shapes = vec![
        rounded_rect((3.5, 3.5, 12.5, 12.5), 1.0, false, 1.4),
        rounded_rect((5.5, 5.5, 10.5, 10.5), 0.6, false, 1.0),
    ];
    for offset in [5.0_f32, 8.0, 11.0] {
        shapes.push(line((offset, 1.5), (offset, 3.5), 1.2));
        shapes.push(line((offset, 12.5), (offset, 14.5), 1.2));
        shapes.push(line((1.5, offset), (3.5, offset), 1.2));
        shapes.push(line((12.5, offset), (14.5, offset), 1.2));
    }
    shapes
}

fn weather_icon(weather: WeatherIcon) -> Vec<IconPrimitive> {
    match weather {
        WeatherIcon::ClearDay => sun((8.0, 8.0), 2.8, 8, 0.0, 4.6, 6.8),
        WeatherIcon::ClearNight => vec![path(crescent_points(8.0, 8.0, 5.4), true, true, 0.0)],
        WeatherIcon::PartlyCloudyDay => {
            let mut shapes = sun((11.6, 4.8), 2.2, 4, -135.0, 3.2, 4.2);
            shapes.extend(cloud(1.2, 6.2, 0.95));
            shapes
        }
        WeatherIcon::PartlyCloudyNight => {
            let mut shapes = vec![path(crescent_points(11.4, 5.2, 2.8), true, true, 0.0)];
            shapes.extend(cloud(1.2, 6.2, 0.95));
            shapes
        }
        WeatherIcon::Cloudy => cloud(0.5, 3.5, 1.1),
        WeatherIcon::Fog => {
            let mut shapes = cloud(1.2, 1.0, 0.95);
            shapes.push(line((2.2, 11.4), (13.8, 11.4), 1.4));
            shapes.push(line((3.6, 13.6), (12.4, 13.6), 1.4));
            shapes
        }
        WeatherIcon::Drizzle => {
            let mut shapes = cloud(1.2, 0.6, 0.95);
            for x in [5.0_f32, 8.0, 11.0] {
                shapes.push(line((x, 10.2), (x - 0.3, 11.9), 1.4));
            }
            shapes
        }
        WeatherIcon::Rain => {
            let mut shapes = cloud(1.2, 0.4, 0.95);
            for x in [5.2_f32, 8.2, 11.2] {
                shapes.push(line((x, 10.0), (x - 1.1, 13.4), 1.4));
            }
            shapes
        }
        WeatherIcon::FreezingRain => {
            let mut shapes = cloud(1.2, 0.4, 0.95);
            shapes.push(line((5.0, 10.0), (4.2, 13.0), 1.4));
            shapes.push(line((8.0, 10.0), (7.2, 13.0), 1.4));
            shapes.push(circle((11.4, 12.2), 1.2, true, 0.0));
            shapes
        }
        WeatherIcon::Snow => {
            let mut shapes = cloud(1.2, 0.2, 0.95);
            for (x, y) in [(4.8_f32, 11.0_f32), (8.0, 12.6), (11.2, 11.0)] {
                shapes.push(circle((x, y), 1.2, true, 0.0));
            }
            shapes
        }
        WeatherIcon::Thunderstorm => {
            let mut shapes = cloud(1.2, 0.2, 0.95);
            shapes.push(path(
                vec![
                    (9.4, 8.6),
                    (6.6, 12.6),
                    (8.3, 12.6),
                    (7.2, 15.6),
                    (10.8, 11.2),
                    (9.0, 11.2),
                    (10.4, 8.6),
                ],
                true,
                true,
                0.0,
            ));
            shapes
        }
        WeatherIcon::ThunderstormHail => {
            let mut shapes = cloud(1.2, 0.2, 0.95);
            shapes.push(path(
                vec![
                    (7.8, 8.6),
                    (5.6, 12.0),
                    (6.9, 12.0),
                    (6.1, 14.8),
                    (9.0, 11.0),
                    (7.5, 11.0),
                    (8.6, 8.6),
                ],
                true,
                true,
                0.0,
            ));
            shapes.push(circle((11.6, 12.6), 1.3, true, 0.0));
            shapes
        }
        WeatherIcon::Unknown => vec![
            circle((8.0, 8.0), 5.6, false, 1.4),
            line((5.6, 8.0), (10.4, 8.0), 1.4),
        ],
    }
}

fn sun(
    center: (f32, f32),
    radius: f32,
    ray_count: usize,
    start_deg: f32,
    ray_start: f32,
    ray_end: f32,
) -> Vec<IconPrimitive> {
    let mut shapes = vec![circle(center, radius, true, 0.0)];
    let step = 360.0 / ray_count as f32;
    for index in 0..ray_count {
        let angle = (start_deg + step * index as f32).to_radians();
        let (sin, cos) = angle.sin_cos();
        shapes.push(line(
            (center.0 + ray_start * cos, center.1 + ray_start * sin),
            (center.0 + ray_end * cos, center.1 + ray_end * sin),
            1.4,
        ));
    }
    shapes
}

/// Nuvem preenchida: três círculos e uma base arredondada, em coordenadas locais
/// (largura ~11,6 e altura ~8,2) transladados por `(tx, ty)` e escalados por `scale`.
fn cloud(tx: f32, ty: f32, scale: f32) -> Vec<IconPrimitive> {
    let map = |x: f32, y: f32| (tx + x * scale, ty + y * scale);
    vec![
        rounded_rect(
            {
                let (l, t) = map(1.0, 5.2);
                let (r, b) = map(12.2, 8.2);
                (l, t, r, b)
            },
            1.5 * scale,
            true,
            0.0,
        ),
        circle(map(3.4, 5.6), 2.6 * scale, true, 0.0),
        circle(map(6.4, 3.2), 3.2 * scale, true, 0.0),
        circle(map(9.8, 5.4), 2.6 * scale, true, 0.0),
    ]
}

/// Contorno de lua crescente: arco externo de um círculo menos o arco de um círculo
/// de corte deslocado para cima e para a direita.
fn crescent_points(cx: f32, cy: f32, r: f32) -> Vec<(f32, f32)> {
    const DX: f32 = 0.42;
    const DY: f32 = -0.34;
    const R2: f32 = 0.86;
    let d = (DX * DX + DY * DY).sqrt();
    let a = (1.0 - R2 * R2 + d * d) / (2.0 * d);
    let h = (1.0 - a * a).max(0.0).sqrt();
    let base_x = a * DX / d;
    let base_y = a * DY / d;
    let perp_x = -DY / d;
    let perp_y = DX / d;
    let p1 = (base_x + h * perp_x, base_y + h * perp_y);
    let p2 = (base_x - h * perp_x, base_y - h * perp_y);

    let a1 = p1.1.atan2(p1.0);
    let mut a2 = p2.1.atan2(p2.0);
    while a2 < a1 {
        a2 += std::f32::consts::TAU;
    }
    let q1 = (p1.1 - DY).atan2(p1.0 - DX);
    let mut q2 = (p2.1 - DY).atan2(p2.0 - DX);
    while q2 < q1 {
        q2 += std::f32::consts::TAU;
    }

    let mut points = Vec::with_capacity(32);
    let outer_steps = 18;
    for index in 0..=outer_steps {
        let t = a1 + (a2 - a1) * index as f32 / outer_steps as f32;
        points.push((cx + r * t.cos(), cy + r * t.sin()));
    }
    let inner_steps = 12;
    for index in 1..inner_steps {
        let t = q2 + (q1 - q2) * index as f32 / inner_steps as f32;
        points.push((cx + r * (DX + R2 * t.cos()), cy + r * (DY + R2 * t.sin())));
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coord_ok(value: f32) -> bool {
        value.is_finite() && (-0.001..=ICON_BOX + 0.001).contains(&value)
    }

    fn shape_points(shape: &IconPrimitive) -> Vec<(f32, f32)> {
        match shape {
            IconPrimitive::Line { from, to, width } => {
                assert!(*width > 0.0 && *width <= 3.0, "largura inválida: {width}");
                vec![*from, *to]
            }
            IconPrimitive::Circle {
                center,
                radius,
                width,
                filled,
            } => {
                assert!(*radius > 0.0);
                if !filled {
                    assert!(*width > 0.0 && *width <= 3.0);
                }
                vec![
                    (center.0 - radius, center.1 - radius),
                    (center.0 + radius, center.1 + radius),
                ]
            }
            IconPrimitive::RoundedRect {
                rect,
                radius,
                width,
                filled,
            } => {
                assert!(rect.0 < rect.2 && rect.1 < rect.3, "retângulo vazio");
                assert!(*radius >= 0.0);
                if !filled {
                    assert!(*width > 0.0 && *width <= 3.0);
                }
                vec![(rect.0, rect.1), (rect.2, rect.3)]
            }
            IconPrimitive::Path {
                points,
                filled,
                width,
                ..
            } => {
                assert!(points.len() >= 2, "polilinha sem pontos");
                if !filled {
                    assert!(*width > 0.0 && *width <= 3.0);
                }
                points.clone()
            }
        }
    }

    #[test]
    fn every_icon_is_non_empty_and_fits_the_16_dip_box() {
        let icons = all_icons();
        assert_eq!(
            icons.len(),
            18,
            "4 de hardware + 1 termômetro + 13 de clima"
        );
        for icon in icons {
            let shapes = primitives(icon);
            assert!(!shapes.is_empty(), "{icon:?} sem primitivas");
            for shape in &shapes {
                for (x, y) in shape_points(shape) {
                    assert!(coord_ok(x), "{icon:?} x fora da caixa: {x} em {shape:?}");
                    assert!(coord_ok(y), "{icon:?} y fora da caixa: {y} em {shape:?}");
                }
            }
        }
    }

    #[test]
    fn every_icon_has_a_distinct_drawing() {
        let mut seen = std::collections::BTreeSet::new();
        for icon in all_icons() {
            let signature = format!("{:?}", primitives(icon));
            assert!(seen.insert(signature), "ícone duplicado: {icon:?}");
        }
    }

    #[test]
    fn hardware_icons_show_fan_and_pins() {
        let gpu = primitives(IconKind::Gpu);
        assert!(
            gpu.iter()
                .any(|s| matches!(s, IconPrimitive::RoundedRect { filled: false, .. })),
            "GPU precisa do contorno da placa"
        );
        assert!(
            gpu.iter().any(|s| matches!(
                s,
                IconPrimitive::Circle {
                    filled: false,
                    radius,
                    ..
                } if *radius >= 1.5
            )),
            "GPU precisa da ventoinha"
        );

        let cpu = primitives(IconKind::Cpu);
        let pins = cpu
            .iter()
            .filter(|s| matches!(s, IconPrimitive::Line { .. }))
            .count();
        assert!(pins >= 12, "CPU precisa de pinos nos quatro lados: {pins}");
        assert!(
            cpu.iter()
                .any(|s| matches!(s, IconPrimitive::RoundedRect { filled: false, .. }))
        );
    }

    #[test]
    fn none_icon_has_no_primitives() {
        assert!(primitives(IconKind::None).is_empty());
    }

    #[test]
    fn new_hardware_icons_have_their_signature_marks() {
        let fan = primitives(IconKind::GpuFan);
        assert!(
            fan.iter().any(|s| matches!(
                s,
                IconPrimitive::Circle {
                    filled: false,
                    radius,
                    ..
                } if *radius >= 5.0
            )),
            "ventoinha precisa do anel externo"
        );
        assert!(
            fan.iter().any(|s| matches!(
                s,
                IconPrimitive::Circle {
                    filled: true,
                    radius,
                    ..
                } if *radius <= 1.5
            )),
            "ventoinha precisa do cubo central"
        );
        assert_eq!(
            fan.iter()
                .filter(|s| matches!(
                    s,
                    IconPrimitive::Path {
                        filled: true,
                        closed: true,
                        ..
                    }
                ))
                .count(),
            4,
            "ventoinha precisa de 4 pás preenchidas"
        );

        let circuit = primitives(IconKind::CpuCircuit);
        assert!(
            circuit
                .iter()
                .any(|s| matches!(s, IconPrimitive::RoundedRect { filled: false, .. })),
            "circuito precisa do chip central"
        );
        assert!(
            circuit
                .iter()
                .any(|s| matches!(s, IconPrimitive::Circle { filled: true, .. })),
            "circuito precisa do núcleo"
        );
        assert_eq!(
            circuit
                .iter()
                .filter(|s| matches!(s, IconPrimitive::Circle { filled: false, .. }))
                .count(),
            4,
            "circuito precisa de 4 contatos"
        );
        assert!(
            circuit
                .iter()
                .filter(|s| matches!(s, IconPrimitive::Line { .. }))
                .count()
                >= 4,
            "circuito precisa de 4 trilhas"
        );

        let thermometer = primitives(IconKind::Thermometer);
        assert!(
            thermometer
                .iter()
                .any(|s| matches!(s, IconPrimitive::RoundedRect { filled: false, .. })),
            "termômetro precisa da haste"
        );
        assert!(
            thermometer.iter().any(|s| matches!(
                s,
                IconPrimitive::Circle {
                    filled: true,
                    radius,
                    ..
                } if *radius >= 2.5
            )),
            "termômetro precisa do bulbo"
        );
        assert!(
            thermometer
                .iter()
                .any(|s| matches!(s, IconPrimitive::Line { .. }))
        );
    }

    #[test]
    fn weather_icons_carry_their_signature_marks() {
        let count = |icon: IconKind, pred: &dyn Fn(&IconPrimitive) -> bool| {
            primitives(icon).iter().filter(|s| pred(s)).count()
        };

        // Sol: disco preenchido e raios.
        let clear_day = IconKind::Weather(WeatherIcon::ClearDay);
        assert!(
            count(clear_day, &|s| matches!(
                s,
                IconPrimitive::Circle { filled: true, .. }
            )) >= 1
        );
        assert!(count(clear_day, &|s| matches!(s, IconPrimitive::Line { .. })) >= 6);

        // Lua: polígono preenchido em crescente, sem disco solar cheio.
        let clear_night = IconKind::Weather(WeatherIcon::ClearNight);
        assert!(
            count(clear_night, &|s| matches!(
                s,
                IconPrimitive::Path {
                    filled: true,
                    closed: true,
                    ..
                }
            )) >= 1
        );

        // Nuvem: círculos preenchidos.
        for weather in [
            WeatherIcon::Cloudy,
            WeatherIcon::PartlyCloudyDay,
            WeatherIcon::PartlyCloudyNight,
        ] {
            let icon = IconKind::Weather(weather);
            assert!(
                count(icon, &|s| matches!(
                    s,
                    IconPrimitive::Circle { filled: true, .. }
                )) >= 1,
                "{weather:?}"
            );
        }

        // Chuva: linhas inclinadas abaixo da nuvem (y > 10).
        let rain = IconKind::Weather(WeatherIcon::Rain);
        assert!(
            count(
                rain,
                &|s| matches!(s, IconPrimitive::Line { from, .. } if from.1 >= 10.0)
            ) >= 3
        );
        let drizzle = IconKind::Weather(WeatherIcon::Drizzle);
        assert!(
            count(
                drizzle,
                &|s| matches!(s, IconPrimitive::Line { from, .. } if from.1 >= 10.0)
            ) >= 3
        );

        // Neve: flocos (círculos preenchidos pequenos).
        let snow = IconKind::Weather(WeatherIcon::Snow);
        assert!(
            count(
                snow,
                &|s| matches!(s, IconPrimitive::Circle { filled: true, radius, center, .. } if *radius <= 1.3 && center.1 >= 10.0)
            ) >= 3
        );

        // Nevoeiro: linhas horizontais.
        let fog = IconKind::Weather(WeatherIcon::Fog);
        assert!(
            count(
                fog,
                &|s| matches!(s, IconPrimitive::Line { from, to, .. } if (from.1 - to.1).abs() < 0.01 && from.1 >= 10.0)
            ) >= 2
        );

        // Tempestade: relâmpago (polígono fechado preenchido abaixo da nuvem).
        let storm = IconKind::Weather(WeatherIcon::Thunderstorm);
        assert!(
            count(
                storm,
                &|s| matches!(s, IconPrimitive::Path { filled: true, closed: true, points, .. } if points.iter().any(|p| p.1 >= 14.0))
            ) >= 1
        );
        let hail = IconKind::Weather(WeatherIcon::ThunderstormHail);
        assert!(
            count(
                hail,
                &|s| matches!(s, IconPrimitive::Circle { filled: true, center, .. } if center.1 >= 11.5)
            ) >= 1
        );

        // Chuva congelante: gota + floco.
        let freezing = IconKind::Weather(WeatherIcon::FreezingRain);
        assert!(
            count(
                freezing,
                &|s| matches!(s, IconPrimitive::Circle { filled: true, center, .. } if center.1 >= 11.0)
            ) >= 1
        );

        // Desconhecido: contorno com traço (não é um sol nem nuvem).
        let unknown = IconKind::Weather(WeatherIcon::Unknown);
        assert!(
            count(unknown, &|s| matches!(
                s,
                IconPrimitive::Circle { filled: false, .. }
            )) == 1
        );
        assert!(count(unknown, &|s| matches!(s, IconPrimitive::Line { .. })) >= 1);
    }
}
