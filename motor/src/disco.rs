use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::Res;

/// Mesmo nome e formato do antigo AtualizarMod.exe, para um reconhecer o outro.
pub const MANIFESTO: &str = ".atualizador_manifesto.json";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Manifesto {
    pub commit: String,
    /// Caminho dentro da pasta do mod -> hash do git.
    pub arquivos: BTreeMap<String, String>,
    /// Código curto do conteúdo. O AtualizarMod.exe não grava este campo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codigo: Option<String>,
}

impl Manifesto {
    pub fn ler(pasta: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(pasta.join(MANIFESTO)).ok()?).ok()
    }
    pub fn gravar(&self, pasta: &Path) -> Res<()> {
        let dados = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        fs::write(pasta.join(MANIFESTO), dados).map_err(|e| erro_disco(&pasta.join(MANIFESTO), e))
    }
}

/// Aceita só caminhos relativos comuns, que não saem da pasta de destino.
pub fn caminho_seguro(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.contains(['\\', ':', '\0'])
        && rel.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

pub fn juntar(base: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(base.to_path_buf(), |p, parte| p.join(parte))
}

/// Tamanho e hash de um arquivo publicado.
#[derive(Clone, Debug, PartialEq)]
pub struct Publicado {
    pub sha: String,
    pub bytes: u64,
}

pub fn sha_dados(dados: &[u8]) -> String {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", dados.len()));
    h.update(dados);
    format!("{:x}", h.finalize())
}

/// SHA-1 no formato do git, o mesmo que o GitHub informa para cada arquivo.
pub fn sha_blob(caminho: &Path) -> std::io::Result<String> {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", fs::metadata(caminho)?.len()));
    sha_arquivo(caminho, h)
}

fn sha_arquivo(caminho: &Path, mut h: Sha1) -> std::io::Result<String> {
    let mut f = fs::File::open(caminho)?;
    let mut buf = vec![0; 1 << 18];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

/// Código de 8 letras do conteúdo da pasta, igual em todos os computadores com o mod
/// idêntico. É o mesmo cálculo do MonitorDesync.exe, que os jogadores já comparam.
pub fn codigo_da_pasta(pasta: &Path) -> Res<String> {
    let arquivos: Vec<_> = listar(pasta)?.into_iter().filter(|r| r != MANIFESTO).collect();
    let linhas = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let parte = arquivos.len().div_ceil(linhas).max(1);
    let mut hashes: Vec<(String, String)> = std::thread::scope(|s| {
        let partes: Vec<_> = arquivos
            .chunks(parte)
            .map(|c| {
                s.spawn(move || {
                    c.iter()
                        .map(|rel| {
                            let p = juntar(pasta, rel);
                            let sha = sha_arquivo(&p, Sha1::new()).map_err(|e| erro_disco(&p, e))?;
                            Ok((rel.to_lowercase(), sha))
                        })
                        .collect::<Res<Vec<_>>>()
                })
            })
            .collect();
        partes.into_iter().map(|t| t.join().unwrap()).collect::<Res<Vec<_>>>()
    })?
    .concat();
    hashes.sort();
    let texto: Vec<_> = hashes.iter().map(|(rel, sha)| format!("{sha}  {rel}")).collect();
    Ok(format!("{:X}", Sha1::digest(texto.join("\n")))[..8].to_string())
}

pub fn listar(pasta: &Path) -> Res<Vec<String>> {
    fn andar(base: &Path, rel: &str, saida: &mut Vec<String>) -> std::io::Result<()> {
        for e in fs::read_dir(juntar_opcional(base, rel))? {
            let e = e?;
            let nome = e.file_name().to_string_lossy().into_owned();
            let novo = if rel.is_empty() { nome } else { format!("{rel}/{nome}") };
            if e.file_type()?.is_dir() {
                andar(base, &novo, saida)?;
            } else {
                saida.push(novo);
            }
        }
        Ok(())
    }
    fn juntar_opcional(base: &Path, rel: &str) -> PathBuf {
        if rel.is_empty() { base.to_path_buf() } else { juntar(base, rel) }
    }
    let mut saida = Vec::new();
    andar(pasta, "", &mut saida).map_err(|e| erro_disco(pasta, e))?;
    Ok(saida)
}

/// Move um arquivo, criando a pasta de destino e trocando o que já estiver lá.
pub fn mover(de: &Path, para: &Path) -> Res<()> {
    if let Some(pai) = para.parent() {
        fs::create_dir_all(pai).map_err(|e| erro_disco(pai, e))?;
    }
    fs::rename(de, para).map_err(|e| erro_disco(para, e))
}

pub fn apagar_pastas_vazias(pasta: &Path) {
    if let Ok(itens) = fs::read_dir(pasta) {
        for e in itens.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                apagar_pastas_vazias(&e.path());
                let _ = fs::remove_dir(e.path()); // só funciona se estiver vazia
            }
        }
    }
}

pub fn erro_disco(caminho: &Path, e: std::io::Error) -> String {
    let motivo = match e.kind() {
        std::io::ErrorKind::PermissionDenied => {
            "o arquivo está em uso ou protegido. Feche o jogo e tente de novo".to_string()
        }
        std::io::ErrorKind::StorageFull => "o disco está cheio".to_string(),
        // 32 no Windows: outro programa está usando o arquivo.
        _ if cfg!(windows) && e.raw_os_error() == Some(32) => {
            "outro programa está usando o arquivo. Feche o jogo e tente de novo".to_string()
        }
        _ => e.to_string(),
    };
    format!("Não consegui mexer em {}: {motivo}.", caminho.display())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn hash_igual_ao_do_git() {
        // printf 'ola\n' | git hash-object --stdin
        assert_eq!(sha_dados(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
    }

    #[test]
    fn codigo_igual_ao_do_monitor() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("Events")).unwrap();
        fs::write(d.path().join("Events/B.txt"), "b").unwrap();
        fs::write(d.path().join("a.txt"), "a").unwrap();
        fs::write(d.path().join(MANIFESTO), "{}").unwrap();
        // Valor calculado por impressao_digital, do monitor_desync.py.
        assert_eq!(codigo_da_pasta(d.path()).unwrap(), "68F2F07F");
    }

    #[test]
    fn caminhos_perigosos() {
        for ruim in ["", "..", "a/../b", "/etc", "C:/x", "a\\b", "a//b", "./a"] {
            assert!(!caminho_seguro(ruim), "{ruim}");
        }
        assert!(caminho_seguro("common/traits/00_traits.txt"));
    }
}
