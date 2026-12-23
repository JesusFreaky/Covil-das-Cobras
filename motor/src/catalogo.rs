use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{disco::caminho_seguro, Res};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Catalogo {
    pub jogos: BTreeMap<String, Jogo>,
    pub mods: Vec<Mod>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Jogo {
    pub nome: String,
    /// Pasta do jogo dentro de "Documentos/Paradox Interactive".
    pub pasta: String,
    /// Programas que indicam que o jogo está aberto.
    #[serde(default)]
    pub processos: Vec<String>,
    pub steam: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mod {
    pub id: String,
    pub nome: String,
    pub resumo: String,
    pub jogo: String,
    pub brasao: String,
    pub disponivel: bool,
    /// "dono/repositorio"
    pub repo: String,
    pub ramo: String,
    pub pasta_no_repo: String,
    /// Arquivo .mod que vai para a pasta "mod" do jogo.
    pub descritor: String,
    pub novidades: Option<String>,
    /// Tamanho aproximado do pacote completo, só para mostrar o andamento.
    pub pacote_mb: Option<u64>,
}

impl Mod {
    /// Nome da pasta do mod no computador.
    pub fn pasta_local(&self) -> &str {
        ultimo(&self.pasta_no_repo)
    }
    pub fn descritor_local(&self) -> &str {
        ultimo(&self.descritor)
    }
}

fn ultimo(caminho: &str) -> &str {
    caminho.rsplit('/').next().unwrap_or(caminho)
}

impl Catalogo {
    pub fn achar(&self, id: &str) -> Res<(&Mod, &Jogo)> {
        let m = self
            .mods
            .iter()
            .find(|m| m.id == id)
            .ok_or("Esse mod não está no catálogo.")?;
        Ok((m, &self.jogos[&m.jogo]))
    }
}

/// Lê o catálogo e recusa qualquer entrada que possa gravar fora da pasta do jogo.
pub fn ler_catalogo(texto: &str) -> Res<Catalogo> {
    let c: Catalogo =
        serde_json::from_str(texto).map_err(|e| format!("Catálogo inválido: {e}"))?;
    for j in c.jogos.values() {
        if !caminho_seguro(&j.pasta) {
            return Err(format!("Catálogo inválido: pasta do jogo {}", j.nome));
        }
    }
    for m in &c.mods {
        let ruim = |oque: &str| Err(format!("Catálogo inválido: {oque} de {}", m.nome));
        if !c.jogos.contains_key(&m.jogo) {
            return ruim("jogo");
        }
        if m.id.is_empty() || !m.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return ruim("id");
        }
        if !m.disponivel {
            continue;
        }
        if !caminho_seguro(&m.pasta_no_repo) {
            return ruim("pasta");
        }
        if !caminho_seguro(&m.descritor) || !m.descritor.ends_with(".mod") {
            return ruim("descritor");
        }
        if m.repo.split('/').count() != 2 || m.ramo.is_empty() {
            return ruim("repositório");
        }
    }
    Ok(c)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn catalogo_do_app_e_valido() {
        let c = ler_catalogo(include_str!("../../catalogo.json")).unwrap();
        let (m, _) = c.achar("mythological").unwrap();
        assert_eq!(m.pasta_local(), "Mythological Enhancement - CleanSlate");
    }

    #[test]
    fn recusa_pasta_fora_do_jogo() {
        let texto = include_str!("../../catalogo.json").replace(
            "\"mod/Mythological Enhancement - CleanSlate\"",
            "\"mod/../../..\"",
        );
        assert!(ler_catalogo(&texto).is_err());
    }
}
