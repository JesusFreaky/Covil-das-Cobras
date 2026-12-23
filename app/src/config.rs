use std::{collections::BTreeMap, fs, path::PathBuf};

use motor::Res;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Pasta de cada jogo, só quando a pessoa escolheu à mão.
    pub pastas: BTreeMap<String, PathBuf>,
    pub aparencia: Aparencia,
    /// Atualiza os mods instalados assim que o app abre.
    pub automatico: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Aparencia {
    /// Matiz da cor, de 0 a 360.
    pub matiz: f32,
    /// Intensidade da cor, de 0 (cinza) a 1.
    pub intensidade: f32,
    /// "sistema", "claro" ou "escuro".
    pub modo: String,
}

impl Default for Aparencia {
    fn default() -> Self {
        Self { matiz: 25.0, intensidade: 0.85, modo: "sistema".into() }
    }
}

pub fn pasta(app: &AppHandle) -> Res<PathBuf> {
    let p = app.path().app_config_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&p).map_err(|e| e.to_string())?;
    Ok(p)
}

impl Config {
    pub fn ler(app: &AppHandle) -> Self {
        pasta(app)
            .ok()
            .and_then(|p| fs::read(p.join("config.json")).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn gravar(&self, app: &AppHandle) -> Res<()> {
        let dados = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        fs::write(pasta(app)?.join("config.json"), dados)
            .map_err(|e| format!("Não consegui guardar os ajustes: {e}"))
    }
}
