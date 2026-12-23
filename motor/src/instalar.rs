use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        Mutex,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use reqwest::blocking::Client;
use serde::Serialize;

use crate::{
    disco::{
        apagar_pastas_vazias, caminho_seguro, codigo_da_pasta, erro_disco, juntar, listar, mover, sha_blob,
        sha_dados, Publicado,
    },
    github, Manifesto, Mod, Res, CANCELADO, MANIFESTO,
};

/// Acima disso, um pacote único é bem mais rápido que arquivo por arquivo.
pub const LIMITE_AVULSOS: usize = 400;
const LIMITE_AVULSOS_BYTES: u64 = 120 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Etapa {
    /// Contagem em arquivos, como em Separando e Instalando.
    Conferindo,
    /// Contagem em bytes.
    Baixando,
    /// Contagem em bytes. O total é só uma estimativa, ou zero se não houver uma.
    BaixandoSemTotal,
    Separando,
    Instalando,
}

#[derive(Clone, Debug, Serialize)]
pub struct Andamento {
    pub etapa: Etapa,
    pub feito: u64,
    pub total: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Resultado {
    pub commit: String,
    pub arquivos: usize,
    pub baixados: usize,
    pub sobras: usize,
    pub pasta_sobras: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Situacao {
    Ausente,
    /// A pasta existe, mas não se sabe qual versão está nela.
    Desconhecida,
    Instalado { commit: String, codigo: String },
}

type Arquivos = BTreeMap<String, Publicado>;

pub fn situacao(m: &Mod, pasta_mod: &Path) -> Situacao {
    let alvo = pasta_mod.join(m.pasta_local());
    if !alvo.is_dir() {
        return Situacao::Ausente;
    }
    match Manifesto::ler(&alvo) {
        Some(mut x) if !x.commit.is_empty() => {
            if x.codigo.is_none() {
                x.codigo = codigo_da_pasta(&alvo).ok();
                let _ = x.gravar(&alvo);
            }
            Situacao::Instalado { commit: x.commit, codigo: x.codigo.unwrap_or_default() }
        }
        _ => Situacao::Desconhecida,
    }
}

struct Contexto<'a> {
    c: &'a Client,
    m: &'a Mod,
    commit: String,
    alvo: PathBuf,
    /// Tudo é baixado e conferido aqui antes de tocar na pasta do mod.
    preparo: PathBuf,
    parar: &'a AtomicBool,
    avisar: Aviso<'a>,
}

/// Repassa o andamento no máximo umas 12 vezes por segundo.
struct Aviso<'a> {
    f: &'a (dyn Fn(Andamento) + Sync),
    ultimo: Mutex<Option<(Etapa, Instant)>>,
}

impl Aviso<'_> {
    fn dizer(&self, etapa: Etapa, feito: u64, total: u64) {
        let mut u = self.ultimo.lock().unwrap();
        let recente = u.is_some_and(|(e, t)| e == etapa && t.elapsed().as_millis() < 80);
        if recente && feito != total {
            return;
        }
        *u = Some((etapa, Instant::now()));
        drop(u);
        (self.f)(Andamento { etapa, feito, total });
    }
}

impl Contexto<'_> {
    fn checar(&self) -> Res<()> {
        if self.parar.load(Ordering::Relaxed) {
            Err(CANCELADO.into())
        } else {
            Ok(())
        }
    }

    /// Roda `f` em vários itens ao mesmo tempo e devolve o primeiro erro.
    fn em_paralelo<T: Sync>(
        &self,
        itens: &[T],
        linhas: usize,
        contar: Option<Etapa>,
        f: impl Fn(&T) -> Res<()> + Sync,
    ) -> Res<()> {
        let (proximo, feitos) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let erro: Mutex<Option<String>> = Mutex::new(None);
        std::thread::scope(|s| {
            for _ in 0..linhas.min(itens.len()) {
                s.spawn(|| {
                    while let Some(item) = itens.get(proximo.fetch_add(1, Ordering::Relaxed)) {
                        if erro.lock().unwrap().is_some() {
                            return;
                        }
                        if let Err(e) = self.checar().and_then(|_| f(item)) {
                            erro.lock().unwrap().get_or_insert(e);
                            return;
                        }
                        let n = feitos.fetch_add(1, Ordering::Relaxed) + 1;
                        if let Some(etapa) = contar {
                            self.avisar.dizer(etapa, n as u64, itens.len() as u64);
                        }
                    }
                });
            }
        });
        erro.into_inner().unwrap().map_or(Ok(()), Err)
    }

    /// Arquivos da versão publicada que faltam ou estão diferentes no computador.
    fn conferir(&self, certo: &Arquivos) -> Res<BTreeSet<String>> {
        let itens: Vec<_> = certo.iter().collect();
        let faltam = Mutex::new(BTreeSet::new());
        let linhas = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
        self.em_paralelo(&itens, linhas, Some(Etapa::Conferindo), |(rel, p)| {
            if !sha_blob(&juntar(&self.alvo, rel)).is_ok_and(|s| s == p.sha) {
                faltam.lock().unwrap().insert(rel.to_string());
            }
            Ok(())
        })?;
        Ok(faltam.into_inner().unwrap())
    }

    fn preparar(&self, rel: &str, dados: &[u8]) -> Res<()> {
        let destino = juntar(&self.preparo.join("mod"), rel);
        let pai = destino.parent().unwrap();
        fs::create_dir_all(pai).map_err(|e| erro_disco(pai, e))?;
        fs::write(&destino, dados).map_err(|e| erro_disco(&destino, e))
    }

    fn baixar_avulsos(&self, faltam: &BTreeSet<String>, certo: &Arquivos) -> Res<()> {
        let itens: Vec<_> = faltam.iter().collect();
        let total = itens.iter().map(|r| certo[*r].bytes).sum();
        let lido = AtomicU64::new(0);
        self.avisar.dizer(Etapa::Baixando, 0, total);
        self.em_paralelo(&itens, 16, None, |rel| {
            let caminho = format!("{}/{rel}", self.m.pasta_no_repo);
            let dados = github::arquivo_do_repo(self.c, self.m, &self.commit, &caminho)?;
            if sha_dados(&dados) != certo[*rel].sha {
                return Err(corrompido(rel));
            }
            let n = dados.len() as u64;
            self.avisar
                .dizer(Etapa::Baixando, lido.fetch_add(n, Ordering::Relaxed) + n, total);
            self.preparar(rel, &dados)
        })
    }

    /// Baixa a versão inteira e separa o que falta. Sem a lista da API, o próprio
    /// pacote diz quais são os arquivos do mod. Devolve os arquivos da versão.
    fn baixar_pacote(&self, certo: Option<&Arquivos>, faltam: &mut BTreeSet<String>) -> Res<Arquivos> {
        let arq = self.preparo.join("pacote");
        let parar = || self.parar.load(Ordering::Relaxed);
        let rapido = github::pacote_rapido(
            self.c,
            self.m,
            &self.commit,
            &arq,
            &|lido, total| self.avisar.dizer(Etapa::Baixando, lido, total),
            &parar,
        )?;
        let mut vistos = Arquivos::new();
        if rapido {
            self.separar_tar(&arq, certo, faltam, &mut vistos)?;
        } else {
            let estimado = self.m.pacote_mb.unwrap_or(0) << 20;
            github::pacote(
                self.c,
                self.m,
                &self.commit,
                &arq,
                &|lido| self.avisar.dizer(Etapa::BaixandoSemTotal, lido, estimado),
                &parar,
            )?;
            self.separar_zip(&arq, certo, faltam, &mut vistos)?;
        }
        let _ = fs::remove_file(&arq);
        if vistos.is_empty() || certo.is_some() && faltam.iter().any(|r| !vistos.contains_key(r)) {
            return Err("O pacote veio sem alguns arquivos do mod. Tente de novo.".into());
        }
        Ok(certo.cloned().unwrap_or(vistos))
    }

    /// Pacote do workflow "Pacotes": só a pasta do mod, em .tar.zst.
    fn separar_tar(
        &self,
        arq: &Path,
        certo: Option<&Arquivos>,
        faltam: &mut BTreeSet<String>,
        vistos: &mut Arquivos,
    ) -> Res<()> {
        let f = fs::File::open(arq).map_err(|e| erro_disco(arq, e))?;
        let z = zstd::Decoder::new(f).map_err(incompleto)?;
        let mut tar = tar::Archive::new(z);
        let prefixo = format!("{}/", self.m.pasta_local());
        let total = certo.map_or(0, |c| c.len() as u64);
        for e in tar.entries().map_err(incompleto)? {
            self.checar()?;
            let mut e = e.map_err(incompleto)?;
            if !e.header().entry_type().is_file() {
                continue;
            }
            let nome = String::from_utf8_lossy(&e.path_bytes()).into_owned();
            let Some(rel) = nome.strip_prefix(&prefixo) else { continue };
            self.avisar.dizer(Etapa::Separando, vistos.len() as u64 + 1, total);
            self.separar(rel, &mut e, certo, faltam, vistos)?;
        }
        Ok(())
    }

    /// Pacote que o GitHub monta na hora: o repositório inteiro, em .zip.
    fn separar_zip(
        &self,
        arq: &Path,
        certo: Option<&Arquivos>,
        faltam: &mut BTreeSet<String>,
        vistos: &mut Arquivos,
    ) -> Res<()> {
        let f = fs::File::open(arq).map_err(|e| erro_disco(arq, e))?;
        let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(incompleto)?;
        let prefixo = format!("{}/", self.m.pasta_no_repo);
        let total = z.len() as u64;
        for i in 0..z.len() {
            self.checar()?;
            self.avisar.dizer(Etapa::Separando, i as u64 + 1, total);
            let mut e = z.by_index(i).map_err(incompleto)?;
            if e.is_dir() {
                continue;
            }
            // A primeira pasta do pacote é "repositorio-commit/".
            let nome = e.name().to_string();
            let rel = nome.split_once('/').and_then(|(_, r)| r.strip_prefix(&prefixo));
            if let Some(rel) = rel {
                self.separar(rel, &mut e, certo, faltam, vistos)?;
            }
        }
        Ok(())
    }

    /// Confere um arquivo do pacote e guarda, se for um dos que faltam.
    fn separar(
        &self,
        rel: &str,
        conteudo: &mut dyn Read,
        certo: Option<&Arquivos>,
        faltam: &mut BTreeSet<String>,
        vistos: &mut Arquivos,
    ) -> Res<()> {
        if !caminho_seguro(rel) {
            return Err(format!("Nome de arquivo inválido no pacote: {rel}"));
        }
        if let Some(p) = certo.filter(|_| !faltam.contains(rel)).and_then(|c| c.get(rel)) {
            vistos.insert(rel.to_string(), p.clone());
            return Ok(());
        }
        let mut dados = Vec::new();
        conteudo.read_to_end(&mut dados).map_err(incompleto)?;
        let p = Publicado { sha: sha_dados(&dados), bytes: dados.len() as u64 };
        match certo {
            Some(certo) if certo.get(rel).map(|c| &c.sha) != Some(&p.sha) => {
                return Err(corrompido(rel));
            }
            None if sha_blob(&juntar(&self.alvo, rel)).is_ok_and(|s| s == p.sha) => {}
            _ => {
                self.preparar(rel, &dados)?;
                faltam.insert(rel.to_string());
            }
        }
        vistos.insert(rel.to_string(), p);
        Ok(())
    }

    /// Tira da pasta do mod o que não é da versão publicada. O jogo lê qualquer
    /// arquivo que estiver ali, então uma sobra causa desync. Nada é apagado.
    fn guardar_sobras(&self, certo: &Arquivos) -> Res<(usize, Option<PathBuf>)> {
        // No Windows, maiúsculas e minúsculas são o mesmo arquivo.
        let chave = |s: &str| if cfg!(windows) { s.to_lowercase() } else { s.to_string() };
        let esperados: HashSet<_> = certo.keys().map(|r| chave(r)).collect();
        let sobras: Vec<_> = listar(&self.alvo)?
            .into_iter()
            .filter(|r| r != MANIFESTO && !esperados.contains(&chave(r)))
            .collect();
        if sobras.is_empty() {
            return Ok((0, None));
        }
        let agora = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let destino = self
            .alvo
            .with_file_name(format!("{} - sobras", self.m.pasta_local()))
            .join(agora.to_string());
        for rel in &sobras {
            mover(&juntar(&self.alvo, rel), &juntar(&destino, rel))?;
        }
        apagar_pastas_vazias(&self.alvo);
        Ok((sobras.len(), Some(destino)))
    }
}

/// Deixa a pasta do mod idêntica à versão publicada. Confere o conteúdo de todos os
/// arquivos, mesmo se a versão não mudou. Até tudo estar baixado e conferido, a
/// pasta do mod não é tocada: cancelar ou cair a internet não estraga a instalação.
pub fn atualizar(
    c: &Client,
    m: &Mod,
    pasta_mod: &Path,
    parar: &AtomicBool,
    avisar: &(dyn Fn(Andamento) + Sync),
) -> Res<Resultado> {
    let alvo = pasta_mod.join(m.pasta_local());
    let commit = github::commit_do_ramo(c, m)?;
    let preparo = pasta_mod.join(format!(".covil-{}", m.id));
    // Sobra de uma execução interrompida.
    let _ = fs::remove_dir_all(&preparo);
    fs::create_dir_all(&preparo).map_err(|e| erro_disco(&preparo, e))?;
    let ctx = Contexto {
        c,
        m,
        commit,
        alvo,
        preparo,
        parar,
        avisar: Aviso { f: avisar, ultimo: Mutex::new(None) },
    };
    let r = executar(&ctx, pasta_mod);
    let _ = fs::remove_dir_all(&ctx.preparo);
    r
}

fn executar(ctx: &Contexto, pasta_mod: &Path) -> Res<Resultado> {
    // Na mesma versão, o manifesto já diz o hash certo de cada arquivo.
    let conhecido = Manifesto::ler(&ctx.alvo)
        .filter(|x| x.commit == ctx.commit && x.arquivos.keys().all(|r| caminho_seguro(r)))
        .map(|x| x.arquivos)
        .filter(|a| !a.is_empty())
        .map(|a| a.into_iter().map(|(r, sha)| (r, Publicado { sha, bytes: 0 })).collect());
    let mut certo: Option<Arquivos> = match conhecido {
        Some(a) => Some(a),
        None => github::arvore(ctx.c, ctx.m, &ctx.commit).ok(),
    };
    let mut faltam = match &certo {
        Some(certo) => ctx.conferir(certo)?,
        None => BTreeSet::new(),
    };
    // O manifesto não guarda os tamanhos, e sem eles não há como dizer quanto falta.
    if faltam.iter().any(|r| certo.as_ref().is_some_and(|c| c[r].bytes == 0)) {
        if let Ok(a) = github::arvore(ctx.c, ctx.m, &ctx.commit) {
            if faltam.iter().all(|r| a.contains_key(r)) {
                certo = Some(a);
            }
        }
    }
    let certo = match certo {
        Some(certo)
            if faltam.len() <= LIMITE_AVULSOS
                && faltam.iter().map(|r| certo[r].bytes).sum::<u64>() <= LIMITE_AVULSOS_BYTES =>
        {
            if !faltam.is_empty() {
                ctx.baixar_avulsos(&faltam, &certo)?;
            }
            certo
        }
        certo => ctx.baixar_pacote(certo.as_ref(), &mut faltam)?,
    };
    let descritor = github::arquivo_do_repo(ctx.c, ctx.m, &ctx.commit, &ctx.m.descritor)?;
    ctx.checar()?;

    // A partir daqui a pasta do mod muda. Sem manifesto, uma queda no meio aparece
    // como "versão desconhecida" e a próxima execução termina o serviço.
    fs::create_dir_all(&ctx.alvo).map_err(|e| erro_disco(&ctx.alvo, e))?;
    if !faltam.is_empty() {
        let _ = fs::remove_file(ctx.alvo.join(MANIFESTO));
    }
    let total = faltam.len() as u64;
    for (n, rel) in faltam.iter().enumerate() {
        mover(&juntar(&ctx.preparo.join("mod"), rel), &juntar(&ctx.alvo, rel))?;
        ctx.avisar.dizer(Etapa::Instalando, n as u64 + 1, total);
    }
    let (sobras, pasta_sobras) = ctx.guardar_sobras(&certo)?;
    let d = pasta_mod.join(ctx.m.descritor_local());
    fs::write(&d, descritor).map_err(|e| erro_disco(&d, e))?;
    let arquivos = certo.len();
    let codigo = Some(codigo_da_pasta(&ctx.alvo)?);
    let certo = certo.into_iter().map(|(r, p)| (r, p.sha)).collect();
    Manifesto { commit: ctx.commit.clone(), arquivos: certo, codigo }.gravar(&ctx.alvo)?;
    Ok(Resultado {
        commit: ctx.commit.clone(),
        arquivos,
        baixados: faltam.len(),
        sobras,
        pasta_sobras,
    })
}

fn incompleto(_: impl std::fmt::Display) -> String {
    "O pacote veio incompleto. Tente de novo.".into()
}

fn corrompido(rel: &str) -> String {
    format!("O arquivo {rel} veio corrompido. Tente de novo.")
}

/// Apaga a pasta do mod e o descritor. Saves e sobras guardadas ficam.
pub fn remover(m: &Mod, pasta_mod: &Path) -> Res<()> {
    let d = pasta_mod.join(m.descritor_local());
    if d.exists() {
        fs::remove_file(&d).map_err(|e| erro_disco(&d, e))?;
    }
    let alvo = pasta_mod.join(m.pasta_local());
    if alvo.exists() {
        fs::remove_dir_all(&alvo).map_err(|e| erro_disco(&alvo, e))?;
    }
    Ok(())
}
