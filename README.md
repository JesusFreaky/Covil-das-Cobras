# Covil das Cobras

App para Windows que baixa e atualiza os mods do servidor Cobras.

**[Baixar o instalador](https://github.com/jesusfreaky/covil-das-cobras/releases/latest/download/Covil-instalador.exe)**

O instalador não é assinado. Se o Windows avisar, clique em "Mais informações" e em "Executar assim mesmo".

## O que ele faz

- Acha a pasta do jogo sozinho, mesmo com Documentos no OneDrive.
- Baixa só o que mudou e confere cada arquivo com o que está publicado no GitHub.
- Só mexe na pasta do mod depois que tudo chegou certo. Cancelar ou cair a internet não estraga nada.
- Move para uma pasta "sobras" o que não faz parte do mod, porque uma sobra causa desync.
- Mostra o código do mod, que precisa ser igual para todos no multiplayer. É o mesmo código do `MonitorDesync.exe`.
- Baixa em várias conexões e mostra a velocidade, quanto já foi e quanto falta.
- Limpa o cache do jogo e o do mod, sem tocar em saves nem ajustes.
- Atualiza a si mesmo.

Reconhece mods instalados pelo antigo `AtualizarMod.exe`.

## Acrescentar um mod

Edite o `catalogo.json` no `main`. Os apps já instalados leem esse arquivo ao abrir, então não precisa publicar versão nova. O repositório do mod tem que ser público.

| Campo | O que é |
| --- | --- |
| `id` | Nome curto, só letras, números e hífen. Não mude depois. |
| `jogo` | Um dos jogos listados em `jogos`. |
| `disponivel` | `false` mostra o mod como "Em breve". |
| `repo`, `ramo` | De onde baixar. O que entra nesse ramo chega aos jogadores. |
| `pasta_no_repo` | Pasta do mod no repositório. O último nome vira o nome da pasta no computador. |
| `descritor` | Arquivo `.mod` no repositório. |
| `novidades` | Changelog em Markdown, com títulos `##` e listas. Opcional. |
| `pacote_mb` | Tamanho aproximado do download completo. Opcional. |
| `brasao` | Desenho da capa: `lua`, `coroa` ou `cobra`. |

## Pacotes

O workflow "Pacotes" confere os mods a cada 15 minutos e publica cada versão nova compactada na release `pacotes`. É de lá que vêm as instalações completas. Enquanto o pacote de uma versão não existe, o app usa o `.zip` do GitHub, que é maior. Para não esperar, rode o workflow à mão em Actions. O GitHub desliga o horário automático se o repositório ficar 60 dias parado.

## Publicar uma versão do app

Mude `version` no `Cargo.toml` e envie para o `main`. O GitHub Actions gera o instalador e a release.

## Estrutura

- `motor/`: baixar, conferir e instalar. Não depende da interface.
- `app/`: o programa em Tauri.
- `ui/`: a tela, em HTML, CSS e JavaScript puros.

```
cargo test                                   # testes rápidos
cargo test -p motor --release -- --ignored   # instala o mod de verdade em uma pasta temporária
npx @tauri-apps/cli@2.13.1 build             # gera o instalador (no Windows)
```
