use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{
    disco::{caminho_seguro, erro_disco, juntar, listar},
    Mod, Res,
};

/// O que o CK2 recria sozinho ao abrir: bandeiras já convertidas e distâncias navais.
/// Saves, ajustes, regras da partida e logs ficam nas mesmas pastas e não entram aqui.
const CACHES: [&str; 5] = [
    "gfx/flags",
    "gfx/dummy.dds",
    "map/cache",
    "map/navaldist_cache.bin",
    "map/navaldist_cache_chksum.bin",
];

/// Pasta própria do mod dentro da pasta do jogo, a "user_dir" do arquivo .mod.
/// None quando o mod divide a pasta com o jogo original.
pub fn pasta_do_usuario(m: &Mod, pasta_jogo: &Path) -> Option<PathBuf> {
    let texto = fs::read(pasta_jogo.join("mod").join(m.descritor_local())).ok()?;
    let texto = String::from_utf8_lossy(&texto).into_owned();
    let nome = texto.lines().find_map(|l| {
        let (chave, valor) = l.split_once('=')?;
        (chave.trim() == "user_dir").then(|| valor.trim().trim_matches('"').to_string())
    })?;
    (caminho_seguro(&nome) && !nome.contains('/')).then(|| pasta_jogo.join(nome))
}

pub fn tamanho_do_cache(pasta: &Path) -> u64 {
    let tamanho = |p: PathBuf| fs::metadata(p).map_or(0, |m| m.len());
    CACHES
        .iter()
        .map(|c| juntar(pasta, c))
        .map(|p| match p.is_dir() {
            true => listar(&p).map_or(0, |a| a.iter().map(|r| tamanho(juntar(&p, r))).sum()),
            false => tamanho(p),
        })
        .sum()
}

pub fn limpar_cache(pasta: &Path) -> Res<()> {
    for c in CACHES {
        let p = juntar(pasta, c);
        let r = if p.is_dir() {
            fs::remove_dir_all(&p)
        } else if p.exists() {
            fs::remove_file(&p)
        } else {
            continue;
        };
        r.map_err(|e| erro_disco(&p, e))?;
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn limpa_so_o_cache() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        for a in [
            "gfx/flags/c_roma.tga",
            "gfx/dummy.dds",
            "map/navaldist_cache.bin",
            "save games/campanha.ck2",
            "interface/game_rules.txt",
            "settings.txt",
        ] {
            fs::create_dir_all(juntar(p, a).parent().unwrap()).unwrap();
            fs::write(juntar(p, a), "123").unwrap();
        }
        assert_eq!(tamanho_do_cache(p), 9);
        limpar_cache(p).unwrap();
        assert_eq!(tamanho_do_cache(p), 0);
        let mut resto = listar(p).unwrap();
        resto.sort();
        assert_eq!(resto, ["interface/game_rules.txt", "save games/campanha.ck2", "settings.txt"]);
    }

    #[test]
    fn le_a_pasta_do_usuario() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("mod")).unwrap();
        let m = Mod { descritor: "mod/x.mod".into(), ..Default::default() };
        let gravar = |t: &str| fs::write(d.path().join("mod/x.mod"), t).unwrap();
        gravar("name=\"X\"\r\nuser_dir=\"X Y\"\r\n");
        assert_eq!(pasta_do_usuario(&m, d.path()), Some(d.path().join("X Y")));
        for ruim in ["name=\"X\"", "user_dir=\"..\"", "user_dir=\"a/b\"", "user_dir=\"\""] {
            gravar(ruim);
            assert_eq!(pasta_do_usuario(&m, d.path()), None);
        }
    }
}
