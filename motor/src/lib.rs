//! Motor do Covil: descobre a versão publicada de um mod no GitHub, baixa o que
//! mudou e deixa a pasta do mod idêntica a ela. Não depende da interface.

mod cache;
mod catalogo;
mod disco;
mod github;
mod instalar;

pub use cache::{limpar_cache, pasta_do_usuario, tamanho_do_cache};
pub use catalogo::{ler_catalogo, Catalogo, Jogo, Mod};
pub use disco::{codigo_da_pasta, sha_blob, Manifesto, MANIFESTO};
pub use github::{baixar_com_sha256, cliente, commit_do_ramo, texto_do_repo, texto_url};
pub use instalar::{
    atualizar, remover, situacao, Andamento, Etapa, Resultado, Situacao, LIMITE_AVULSOS,
};

pub type Res<T> = Result<T, String>;

/// Mensagem usada quando a pessoa cancela; a interface não a trata como erro.
pub const CANCELADO: &str = "cancelado";
