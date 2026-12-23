use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    thread::sleep,
    time::Duration,
};

use reqwest::{
    blocking::Client,
    header::{CONTENT_RANGE, RANGE},
    StatusCode,
};
use sha2::{Digest, Sha256};

use crate::{
    disco::{caminho_seguro, erro_disco, Publicado},
    Mod, Res, CANCELADO,
};

pub fn cliente() -> Res<Client> {
    Client::builder()
        .user_agent("covil-das-cobras")
        .connect_timeout(Duration::from_secs(15))
        // Sem limite total: o pacote completo pode demorar em internet lenta.
        .timeout(None)
        .build()
        .map_err(|e| e.to_string())
}

fn erro_rede(e: reqwest::Error) -> String {
    match e.status() {
        Some(StatusCode::TOO_MANY_REQUESTS | StatusCode::FORBIDDEN) => {
            "O GitHub pediu para esperar um pouco. Tente de novo em alguns minutos.".into()
        }
        Some(s) => format!("O GitHub respondeu com erro {}.", s.as_u16()),
        None => "Não consegui falar com o GitHub. Confira sua internet.".into(),
    }
}

/// Repete em falhas passageiras; erros definitivos (404, por exemplo) voltam na hora.
fn insistir<T>(mut f: impl FnMut() -> reqwest::Result<T>) -> Res<T> {
    let mut espera = 1;
    loop {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) => {
                let definitivo = e
                    .status()
                    .is_some_and(|s| s.is_client_error() && s != StatusCode::TOO_MANY_REQUESTS);
                if definitivo || espera > 4 {
                    return Err(erro_rede(e));
                }
                sleep(Duration::from_secs(espera));
                espera *= 2;
            }
        }
    }
}

fn bytes(c: &Client, url: &str) -> Res<Vec<u8>> {
    insistir(|| {
        let r = c.get(url).timeout(Duration::from_secs(120)).send()?;
        Ok(r.error_for_status()?.bytes()?.to_vec())
    })
}

pub fn texto_url(c: &Client, url: &str) -> Res<String> {
    Ok(String::from_utf8_lossy(&bytes(c, url)?).into_owned())
}

fn escapar(caminho: &str) -> String {
    let mut s = String::new();
    for b in caminho.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                s.push(b as char)
            }
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

pub fn arquivo_do_repo(c: &Client, m: &Mod, commit: &str, caminho: &str) -> Res<Vec<u8>> {
    let url = format!(
        "https://raw.githubusercontent.com/{}/{commit}/{}",
        m.repo,
        escapar(caminho)
    );
    bytes(c, &url)
}

pub fn texto_do_repo(c: &Client, m: &Mod, commit: &str, caminho: &str) -> Res<String> {
    Ok(String::from_utf8_lossy(&arquivo_do_repo(c, m, commit, caminho)?).into_owned())
}

/// Último commit do ramo, lido pelo protocolo do git. Diferente da API, ele não
/// tem o limite de 60 consultas por hora, então dá para checar sempre que quiser.
pub fn commit_do_ramo(c: &Client, m: &Mod) -> Res<String> {
    let url = format!(
        "https://github.com/{}.git/info/refs?service=git-upload-pack",
        m.repo
    );
    let alvo = format!("refs/heads/{}", m.ramo);
    achar_ref(&texto_url(c, &url)?, &alvo)
        .ok_or_else(|| format!("O ramo {} não existe em {}.", m.ramo, m.repo))
}

fn achar_ref(texto: &str, alvo: &str) -> Option<String> {
    texto.lines().find_map(|linha| {
        let (antes, depois) = linha.split_once(' ')?;
        let nome = depois.split('\0').next()?.trim_end();
        // Antes do hash vem o tamanho da linha, em 4 dígitos (às vezes 8).
        let sha = antes.get(antes.len().checked_sub(40)?..)?;
        (nome == alvo && sha.bytes().all(|b| b.is_ascii_hexdigit())).then(|| sha.to_string())
    })
}

/// Hash de cada arquivo do mod naquela versão. Gasta uma consulta da API.
pub fn arvore(c: &Client, m: &Mod, commit: &str) -> Res<BTreeMap<String, Publicado>> {
    #[derive(serde::Deserialize)]
    struct Item {
        path: String,
        #[serde(rename = "type")]
        tipo: String,
        sha: String,
        #[serde(default)]
        size: u64,
    }
    #[derive(serde::Deserialize)]
    struct Arvore {
        tree: Vec<Item>,
        #[serde(default)]
        truncated: bool,
    }
    let url = format!(
        "https://api.github.com/repos/{}/git/trees/{commit}?recursive=1",
        m.repo
    );
    let a: Arvore = serde_json::from_slice(&bytes(c, &url)?).map_err(|e| e.to_string())?;
    if a.truncated {
        return Err("lista incompleta".into());
    }
    let prefixo = format!("{}/", m.pasta_no_repo);
    let mut saida = BTreeMap::new();
    for i in a.tree.into_iter().filter(|i| i.tipo == "blob") {
        if let Some(rel) = i.path.strip_prefix(&prefixo) {
            if !caminho_seguro(rel) {
                return Err(format!("Nome de arquivo inválido no repositório: {rel}"));
            }
            saida.insert(rel.to_string(), Publicado { sha: i.sha, bytes: i.size });
        }
    }
    if saida.is_empty() {
        return Err(format!("A pasta do mod não existe em {}.", m.repo));
    }
    Ok(saida)
}

/// Onde o workflow "Pacotes" deste repositório publica cada versão compactada.
const PACOTES: &str = "https://github.com/jesusfreaky/covil-das-cobras/releases/download/pacotes";

/// Tamanho de cada pedaço e quantos baixam ao mesmo tempo. Uma conexão só costuma
/// ficar bem abaixo do que a internet da pessoa aguenta.
const PEDACO: u64 = 4 << 20;
const CONEXOES: u64 = 8;

/// Baixa o pacote compactado da versão, feito pelo workflow "Pacotes"
/// depois de cada publicação. Devolve false se ele não existe (ainda não ficou pronto, por exemplo).
pub fn pacote_rapido(
    c: &Client,
    m: &Mod,
    commit: &str,
    destino: &Path,
    andou: &(dyn Fn(u64, u64) + Sync),
    parar: &(dyn Fn() -> bool + Sync),
) -> Res<bool> {
    let url = format!("{PACOTES}/{}-{commit}.tar.zst", m.id);
    let pedir = |de: u64, ate: u64| {
        c.get(&url)
            .header(RANGE, format!("bytes={de}-{ate}"))
            .timeout(Duration::from_secs(180))
            .send()
            .and_then(|r| r.error_for_status())
    };
    let total = insistir(|| pedir(0, 0)).ok().and_then(|r| {
        let v = r.headers().get(CONTENT_RANGE)?.to_str().ok()?;
        v.rsplit('/').next()?.parse::<u64>().ok()
    });
    let Some(total) = total else { return Ok(false) };
    andou(0, total);

    let f = fs::File::create(destino).map_err(|e| erro_disco(destino, e))?;
    f.set_len(total).map_err(|e| erro_disco(destino, e))?;
    let arquivo = Mutex::new(f);
    let (proximo, lido) = (AtomicU64::new(0), AtomicU64::new(0));
    let erro: Mutex<Option<String>> = Mutex::new(None);
    let tentar = |de: u64, ate: u64, dados: &mut Vec<u8>| -> Res<()> {
        let mut r = insistir(|| pedir(de, ate - 1))?;
        let mut buf = vec![0; 1 << 16];
        let fim = dados.len() + (ate - de) as usize;
        while dados.len() < fim {
            if parar() {
                return Err(CANCELADO.into());
            }
            match r.read(&mut buf) {
                Ok(n) if n > 0 => {
                    dados.extend_from_slice(&buf[..n]);
                    andou(lido.fetch_add(n as u64, Ordering::Relaxed) + n as u64, total);
                }
                _ => return Err("A conexão caiu no meio do download. Tente de novo.".into()),
            }
        }
        Ok(())
    };
    let baixar_pedaco = |de: u64| -> Res<()> {
        let ate = (de + PEDACO).min(total);
        let mut dados = Vec::with_capacity(PEDACO as usize);
        for tentativa in 1.. {
            // Continua de onde o pedaço parou.
            match tentar(de + dados.len() as u64, ate, &mut dados) {
                Ok(()) => break,
                Err(e) if e == CANCELADO || tentativa == 5 => return Err(e),
                Err(_) => sleep(Duration::from_secs(tentativa)),
            }
        }
        let mut f = arquivo.lock().unwrap();
        f.seek(SeekFrom::Start(de))
            .and_then(|_| f.write_all(&dados))
            .map_err(|e| erro_disco(destino, e))
    };
    std::thread::scope(|s| {
        for _ in 0..CONEXOES {
            s.spawn(|| loop {
                let de = proximo.fetch_add(PEDACO, Ordering::Relaxed);
                if de >= total || erro.lock().unwrap().is_some() {
                    return;
                }
                let r = if parar() { Err(CANCELADO.into()) } else { baixar_pedaco(de) };
                if let Err(e) = r {
                    erro.lock().unwrap().get_or_insert(e);
                    return;
                }
            });
        }
    });
    erro.into_inner().unwrap().map_or(Ok(true), Err)
}

/// Baixa o repositório inteiro em um .zip.
pub fn pacote(
    c: &Client,
    m: &Mod,
    commit: &str,
    destino: &Path,
    andou: &dyn Fn(u64),
    parar: &dyn Fn() -> bool,
) -> Res<()> {
    let url = format!("https://codeload.github.com/{}/zip/{commit}", m.repo);
    let mut tentativa = 1;
    loop {
        match baixar(c, &url, destino, andou, parar) {
            Ok(()) => return Ok(()),
            Err(e) if e == CANCELADO || tentativa == 3 => return Err(e),
            Err(_) => sleep(Duration::from_secs(tentativa * 2)),
        }
        tentativa += 1;
    }
}

fn baixar(
    c: &Client,
    url: &str,
    destino: &Path,
    andou: &dyn Fn(u64),
    parar: &dyn Fn() -> bool,
) -> Res<()> {
    let mut r = c
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(erro_rede)?;
    let mut f = fs::File::create(destino).map_err(|e| erro_disco(destino, e))?;
    let mut buf = vec![0; 1 << 18];
    let mut total = 0;
    loop {
        if parar() {
            return Err(CANCELADO.into());
        }
        let n = r
            .read(&mut buf)
            .map_err(|_| "A conexão caiu no meio do download.".to_string())?;
        if n == 0 {
            return f.flush().map_err(|e| erro_disco(destino, e));
        }
        f.write_all(&buf[..n]).map_err(|e| erro_disco(destino, e))?;
        total += n as u64;
        andou(total);
    }
}

/// Baixa um arquivo e só o mantém se o SHA-256 for o esperado.
pub fn baixar_com_sha256(
    c: &Client,
    url: &str,
    sha256: &str,
    destino: &Path,
    andou: &dyn Fn(u64),
) -> Res<()> {
    baixar(c, url, destino, andou, &|| false)?;
    let dados = fs::read(destino).map_err(|e| erro_disco(destino, e))?;
    if format!("{:x}", Sha256::digest(&dados)) != sha256.to_lowercase() {
        let _ = fs::remove_file(destino);
        return Err("O arquivo baixado veio diferente do publicado.".into());
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn le_a_resposta_do_git() {
        let s = "0".repeat(40);
        let d = "a".repeat(40);
        let m = "b".repeat(40);
        let t = format!(
            "001e# service=git-upload-pack\n0000015e{s} HEAD\0multi_ack agent=git\n003f{d} refs/heads/develop\n003d{m} refs/heads/main\n0000"
        );
        assert_eq!(achar_ref(&t, "refs/heads/main"), Some(m));
        assert_eq!(achar_ref(&t, "refs/heads/develop"), Some(d));
        assert_eq!(achar_ref(&t, "refs/heads/mai"), None);
    }

    #[test]
    fn escapa_espacos_e_acentos() {
        assert_eq!(escapar("a b/ç#.txt"), "a%20b/%C3%A7%23.txt");
    }
}
