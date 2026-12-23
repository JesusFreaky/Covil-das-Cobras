#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod versao;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};

use config::Config;
use motor::{Andamento, Catalogo, Jogo, Mod, Res, Resultado, Situacao};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

const CATALOGO: &str = "https://raw.githubusercontent.com/jesusfreaky/covil-das-cobras/main/catalogo.json";

struct App {
    catalogo: Mutex<Catalogo>,
    config: Mutex<Config>,
    /// Uma instalação por vez, para duas não disputarem a mesma pasta.
    ocupado: AtomicBool,
    parar: AtomicBool,
}

impl App {
    fn achar(&self, id: &str) -> Res<(Mod, Jogo)> {
        let c = self.catalogo.lock().unwrap();
        let (m, j) = c.achar(id)?;
        Ok((m.clone(), j.clone()))
    }
}

/// Roda fora da linha da interface: rede e disco podem demorar.
async fn ao_fundo<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("Erro interno: {e}"))?
}

/// Pasta do jogo em Documentos. O Windows diz onde Documentos está, mesmo no OneDrive.
fn pasta_do_jogo(app: &AppHandle, id_jogo: &str, jogo: &Jogo) -> Option<PathBuf> {
    let escolhida = app.state::<App>().config.lock().unwrap().pastas.get(id_jogo).cloned();
    if let Some(p) = escolhida.filter(|p| p.is_dir()) {
        return Some(p);
    }
    let docs = app.path().document_dir().ok()?;
    Some(docs.join("Paradox Interactive").join(&jogo.pasta)).filter(|p| p.is_dir())
}

fn pasta_mod(app: &AppHandle, m: &Mod, j: &Jogo) -> Res<PathBuf> {
    pasta_existente(app, m, j).map(|p| p.join("mod"))
}

fn jogo_aberto(j: &Jogo) -> bool {
    let mut s = sysinfo::System::new();
    s.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    s.processes().values().any(|p| {
        let nome = p.name().to_string_lossy();
        j.processos.iter().any(|x| x.eq_ignore_ascii_case(&nome))
    })
}

#[derive(Serialize)]
struct Inicio {
    versao: String,
    config: Config,
    catalogo: Catalogo,
    /// Falso quando o catálogo veio da última vez que houve internet.
    online: bool,
}

#[tauri::command]
async fn iniciar(app: AppHandle) -> Res<Inicio> {
    ao_fundo(move || {
        let estado = app.state::<App>();
        let guardado = config::pasta(&app)?.join("catalogo.json");
        let novo = motor::cliente()
            .and_then(|c| motor::texto_url(&c, CATALOGO))
            .and_then(|t| motor::ler_catalogo(&t).map(|c| (t, c)));
        let online = novo.is_ok();
        if let Ok((texto, c)) = novo {
            let _ = fs::write(&guardado, texto);
            *estado.catalogo.lock().unwrap() = c;
        } else if let Some(c) = fs::read_to_string(&guardado)
            .ok()
            .and_then(|t| motor::ler_catalogo(&t).ok())
        {
            *estado.catalogo.lock().unwrap() = c;
        }
        let r = Inicio {
            versao: app.package_info().version.to_string(),
            config: estado.config.lock().unwrap().clone(),
            catalogo: estado.catalogo.lock().unwrap().clone(),
            online,
        };
        Ok(r)
    })
    .await
}

#[derive(Serialize)]
struct Estado {
    situacao: Situacao,
    pasta: Option<PathBuf>,
    jogo_aberto: bool,
}

/// O que há no computador. Não usa a internet, então a tela aparece na hora.
#[tauri::command]
async fn estado(app: AppHandle, id: String) -> Res<Estado> {
    ao_fundo(move || {
        let (m, j) = app.state::<App>().achar(&id)?;
        let pasta = pasta_do_jogo(&app, &m.jogo, &j);
        Ok(Estado {
            situacao: match &pasta {
                Some(p) if m.disponivel => motor::situacao(&m, &p.join("mod")),
                _ => Situacao::Ausente,
            },
            pasta,
            jogo_aberto: jogo_aberto(&j),
        })
    })
    .await
}

/// Versão publicada no GitHub neste momento.
#[tauri::command]
async fn publicada(app: AppHandle, id: String) -> Res<String> {
    ao_fundo(move || {
        let (m, _) = app.state::<App>().achar(&id)?;
        motor::commit_do_ramo(&motor::cliente()?, &m)
    })
    .await
}

#[tauri::command]
async fn novidades(app: AppHandle, id: String, commit: String) -> Res<Option<String>> {
    ao_fundo(move || {
        let (m, _) = app.state::<App>().achar(&id)?;
        let Some(arquivo) = m.novidades.clone() else { return Ok(None) };
        motor::texto_do_repo(&motor::cliente()?, &m, &commit, &arquivo).map(Some)
    })
    .await
}

#[derive(Clone, Serialize)]
struct Progresso {
    id: String,
    #[serde(flatten)]
    andamento: Andamento,
}

/// Marca o app como ocupado enquanto existir.
struct Vez(AppHandle);

impl Vez {
    fn pegar(app: &AppHandle) -> Res<Self> {
        let e = app.state::<App>();
        if e.ocupado.swap(true, Ordering::SeqCst) {
            return Err("Já tem um mod sendo atualizado. Espere ele terminar.".into());
        }
        e.parar.store(false, Ordering::SeqCst);
        Ok(Self(app.clone()))
    }
}

impl Drop for Vez {
    fn drop(&mut self) {
        self.0.state::<App>().ocupado.store(false, Ordering::SeqCst);
    }
}

fn exigir_jogo_fechado(j: &Jogo) -> Res<()> {
    if jogo_aberto(j) {
        return Err(format!("Feche o {} antes de continuar.", j.nome));
    }
    Ok(())
}

#[tauri::command]
async fn atualizar(app: AppHandle, id: String) -> Res<Resultado> {
    ao_fundo(move || {
        let _vez = Vez::pegar(&app)?;
        let e = app.state::<App>();
        let (m, j) = e.achar(&id)?;
        if !m.disponivel {
            return Err("Esse mod ainda não foi publicado.".into());
        }
        exigir_jogo_fechado(&j)?;
        let pasta = pasta_mod(&app, &m, &j)?;
        motor::atualizar(&motor::cliente()?, &m, &pasta, &e.parar, &|andamento| {
            let _ = app.emit("progresso", Progresso { id: id.clone(), andamento });
        })
    })
    .await
}

#[tauri::command]
fn cancelar(e: State<App>) {
    e.parar.store(true, Ordering::SeqCst);
}

#[tauri::command]
async fn remover(app: AppHandle, id: String) -> Res<()> {
    ao_fundo(move || {
        let _vez = Vez::pegar(&app)?;
        let (m, j) = app.state::<App>().achar(&id)?;
        if !m.disponivel {
            return Err("Esse mod não está instalado.".into());
        }
        exigir_jogo_fechado(&j)?;
        motor::remover(&m, &pasta_mod(&app, &m, &j)?)
    })
    .await
}

#[tauri::command]
fn salvar_aparencia(app: AppHandle, e: State<App>, aparencia: config::Aparencia) -> Res<()> {
    let mut c = e.config.lock().unwrap();
    c.aparencia = aparencia;
    c.gravar(&app)
}

#[tauri::command]
fn salvar_automatico(app: AppHandle, e: State<App>, ligado: bool) -> Res<()> {
    let mut c = e.config.lock().unwrap();
    c.automatico = ligado;
    c.gravar(&app)
}

fn parece_pasta_do_jogo(p: &Path, j: &Jogo) -> bool {
    p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(&j.pasta))
        || p.join("mod").is_dir() && p.join("settings.txt").is_file()
}

/// Abre a janela do sistema para apontar a pasta do jogo. None se a pessoa desistir.
#[tauri::command]
async fn escolher_pasta(app: AppHandle, jogo: String) -> Res<Option<PathBuf>> {
    ao_fundo(move || {
        let e = app.state::<App>();
        let j = e
            .catalogo
            .lock()
            .unwrap()
            .jogos
            .get(&jogo)
            .cloned()
            .ok_or("Esse jogo não está no catálogo.")?;
        let Some(p) = app
            .dialog()
            .file()
            .set_title(format!("Pasta do {} em Documentos", j.nome))
            .blocking_pick_folder()
        else {
            return Ok(None);
        };
        let mut p = p.into_path().map_err(|e| e.to_string())?;
        if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("mod")) {
            p.pop();
        }
        if !parece_pasta_do_jogo(&p, &j) {
            return Err(format!(
                "Essa não parece ser a pasta do {0}. Procure Documentos, Paradox Interactive, {0}.",
                j.pasta
            ));
        }
        let mut c = e.config.lock().unwrap();
        c.pastas.insert(jogo, p.clone());
        c.gravar(&app)?;
        Ok(Some(p))
    })
    .await
}

#[tauri::command]
async fn abrir_pasta(app: AppHandle, id: String) -> Res<()> {
    let (m, j) = app.state::<App>().achar(&id)?;
    let pasta = pasta_mod(&app, &m, &j)?;
    let alvo = pasta.join(m.pasta_local());
    let abrir = if m.disponivel && alvo.is_dir() { alvo } else { pasta };
    app.opener()
        .open_path(abrir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct Caches {
    jogo: u64,
    /// None quando o mod não tem pasta própria e usa o cache do jogo.
    r#mod: Option<u64>,
}

fn pasta_existente(app: &AppHandle, m: &Mod, j: &Jogo) -> Res<PathBuf> {
    pasta_do_jogo(app, &m.jogo, j).ok_or_else(|| format!("Não achei a pasta do {}.", j.nome))
}

#[tauri::command]
async fn caches(app: AppHandle, id: String) -> Res<Caches> {
    ao_fundo(move || {
        let (m, j) = app.state::<App>().achar(&id)?;
        let pasta = pasta_existente(&app, &m, &j)?;
        Ok(Caches {
            jogo: motor::tamanho_do_cache(&pasta),
            r#mod: motor::pasta_do_usuario(&m, &pasta).map(|p| motor::tamanho_do_cache(&p)),
        })
    })
    .await
}

/// `qual` é "jogo" ou "mod".
#[tauri::command]
async fn limpar_cache(app: AppHandle, id: String, qual: String) -> Res<()> {
    ao_fundo(move || {
        let _vez = Vez::pegar(&app)?;
        let (m, j) = app.state::<App>().achar(&id)?;
        exigir_jogo_fechado(&j)?;
        let pasta = pasta_existente(&app, &m, &j)?;
        match qual.as_str() {
            "jogo" => motor::limpar_cache(&pasta),
            "mod" => match motor::pasta_do_usuario(&m, &pasta) {
                Some(p) => motor::limpar_cache(&p),
                None => Err("Esse mod usa o mesmo cache do jogo.".into()),
            },
            _ => Err("Cache desconhecido.".into()),
        }
    })
    .await
}

#[tauri::command]
async fn jogar(app: AppHandle, id: String) -> Res<()> {
    let (_, j) = app.state::<App>().achar(&id)?;
    let steam = j.steam.ok_or("Esse jogo não tem atalho pela Steam.")?;
    app.opener()
        .open_url(format!("steam://rungameid/{steam}"), None::<&str>)
        .map_err(|_| "Não consegui abrir a Steam. Abra o jogo por ela.".into())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(j) = app.get_webview_window("main") {
                let _ = j.unminimize();
                let _ = j.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let embutido = motor::ler_catalogo(include_str!("../../catalogo.json"))?;
            let config = Config::ler(app.handle());
            app.manage(App {
                catalogo: Mutex::new(embutido),
                config: Mutex::new(config),
                ocupado: AtomicBool::new(false),
                parar: AtomicBool::new(false),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            iniciar,
            estado,
            publicada,
            novidades,
            atualizar,
            cancelar,
            remover,
            salvar_aparencia,
            salvar_automatico,
            escolher_pasta,
            abrir_pasta,
            caches,
            limpar_cache,
            jogar,
            versao::versao_nova,
            versao::atualizar_app,
        ])
        .run(tauri::generate_context!())
        .expect("não consegui abrir o Covil");
}
