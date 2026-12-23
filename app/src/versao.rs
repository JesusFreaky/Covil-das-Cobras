//! Atualização do próprio Covil, pela última release do repositório dele.

use motor::Res;
use serde::Deserialize;
use tauri::{AppHandle, Emitter};

use crate::ao_fundo;

const RELEASES: &str = "https://github.com/jesusfreaky/covil-das-cobras/releases";

/// Gerado pelo GitHub Actions junto com o instalador.
#[derive(Deserialize)]
struct Publicada {
    versao: String,
    sha256: String,
}

fn buscar(app: &AppHandle) -> Res<Option<Publicada>> {
    let texto = motor::texto_url(
        &motor::cliente()?,
        &format!("{RELEASES}/latest/download/versao.json"),
    )?;
    let p: Publicada = serde_json::from_str(&texto).map_err(|e| e.to_string())?;
    let nova = semver::Version::parse(&p.versao).map_err(|e| e.to_string())?;
    Ok((nova > app.package_info().version).then_some(p))
}

#[tauri::command]
pub async fn versao_nova(app: AppHandle) -> Res<Option<String>> {
    ao_fundo(move || Ok(buscar(&app)?.map(|p| p.versao))).await
}

/// Baixa o instalador, confere e o abre. O app fecha e volta na versão nova.
#[tauri::command]
pub async fn atualizar_app(app: AppHandle) -> Res<()> {
    ao_fundo(move || {
        let _vez = crate::Vez::pegar(&app)?;
        let p = buscar(&app)?.ok_or("O Covil já está na última versão.")?;
        let destino = std::env::temp_dir().join("Covil-instalador.exe");
        motor::baixar_com_sha256(
            &motor::cliente()?,
            &format!("{RELEASES}/download/v{}/Covil-instalador.exe", p.versao),
            &p.sha256,
            &destino,
            &|lido| {
                let _ = app.emit("progresso_app", lido);
            },
        )?;
        // /P mostra só o andamento, /R reabre o app no fim.
        std::process::Command::new(&destino)
            .args(["/P", "/R", "/UPDATE"])
            .spawn()
            .map_err(|e| format!("Não consegui abrir o instalador: {e}"))?;
        app.exit(0);
        Ok(())
    })
    .await
}
