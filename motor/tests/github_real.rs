//! Teste contra o repositório de verdade: baixa uns 200 MB, então só roda a pedido.
//! cargo test -p motor --release -- --ignored --nocapture
use std::{collections::BTreeSet, fs, sync::atomic::AtomicBool};

use motor::*;

#[test]
#[ignore = "baixa o mod inteiro"]
fn instala_conserta_e_remove() {
    let cat = ler_catalogo(include_str!("../../catalogo.json")).unwrap();
    let (m, _) = cat.achar("mythological").unwrap();
    let c = cliente().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path();
    let parar = AtomicBool::new(false);
    let rodar = || {
        let etapas = std::sync::Mutex::new(BTreeSet::new());
        let t = std::time::Instant::now();
        let r = atualizar(&c, m, base, &parar, &|a| {
            etapas.lock().unwrap().insert(format!("{:?}", a.etapa));
        });
        println!("{:?} {r:?} {:?}", t.elapsed(), etapas.into_inner().unwrap());
        r
    };

    assert_eq!(situacao(m, base), Situacao::Ausente);

    // Cancelar não deixa rastro.
    parar.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(rodar().unwrap_err(), CANCELADO);
    assert_eq!(fs::read_dir(base).unwrap().count(), 0);
    parar.store(false, std::sync::atomic::Ordering::Relaxed);

    let r = rodar().unwrap();
    assert_eq!(r.arquivos, r.baixados);
    let codigo = codigo_da_pasta(&base.join(m.pasta_local())).unwrap();
    println!("código {codigo}");
    assert_eq!(
        situacao(m, base),
        Situacao::Instalado { commit: r.commit.clone(), codigo: codigo.clone() }
    );
    assert!(base.join(m.descritor_local()).is_file());

    // Um arquivo alterado, um apagado e uma sobra.
    let alvo = base.join(m.pasta_local());
    fs::write(alvo.join("cleanslate.jpg"), b"x").unwrap();
    fs::remove_file(alvo.join("PENDENCIAS.md")).unwrap();
    fs::write(alvo.join("common/velho.txt"), b"x").unwrap();
    let r = rodar().unwrap();
    assert_eq!((r.baixados, r.sobras), (2, 1));
    assert!(!alvo.join("common/velho.txt").exists());
    assert!(r.pasta_sobras.unwrap().join("common/velho.txt").is_file());

    // Vindo de outra versão (o manifesto antigo é ignorado) e sem mudanças.
    Manifesto { commit: "0".repeat(40), ..Default::default() }.gravar(&alvo).unwrap();
    assert_eq!(rodar().unwrap().baixados, 0);
    // Manifesto do AtualizarMod.exe, sem o código: ele é calculado na hora.
    let x = Manifesto { codigo: None, ..Manifesto::ler(&alvo).unwrap() };
    x.gravar(&alvo).unwrap();
    assert_eq!(situacao(m, base), Situacao::Instalado { commit: x.commit, codigo });

    remover(m, base).unwrap();
    assert_eq!(situacao(m, base), Situacao::Ausente);
}
