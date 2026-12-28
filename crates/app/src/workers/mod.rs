//! Threads de trabalho do processo principal: sensores, clima e persistência.
//!
//! Todas usam `std::thread` e canais `std::sync::mpsc`; nenhum runtime assíncrono.

pub mod persistence;
pub mod sensors;
pub mod weather;
