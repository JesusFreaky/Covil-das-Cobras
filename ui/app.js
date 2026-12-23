import { desenharEscamas, encherEscamas } from "./escamas.js";
import { mostrarNovidades } from "./novidades.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

const CORES = [
  ["Coral", 25, 0.85],
  ["Naja", 70, 0.7],
  ["Esmeralda", 155, 0.65],
  ["Marinha", 245, 0.8],
  ["Víbora", 310, 0.85],
  ["Mamba", 270, 0.06],
];

let config, catalogo, atual;
/** Por mod: { situacao, pasta, jogo_aberto, publicada, erro, progresso } */
const mods = {};

// Aparência

function pintar() {
  const { matiz, intensidade, modo } = config.aparencia;
  const raiz = document.documentElement;
  raiz.style.setProperty("--h", matiz);
  raiz.style.setProperty("--i", intensidade);
  raiz.dataset.modo = modo;
  $("matiz").value = matiz;
  $("intensidade").value = intensidade;
  document.querySelector(`[name=modo][value=${modo}]`).checked = true;
  for (const b of $("amostras").children) {
    b.setAttribute("aria-pressed", +b.dataset.h === matiz && +b.dataset.i === intensidade);
  }
}

let guardar;
function mudarAparencia(novo) {
  Object.assign(config.aparencia, novo);
  pintar();
  clearTimeout(guardar);
  guardar = setTimeout(() => invoke("salvar_aparencia", { aparencia: config.aparencia }).catch(avisar), 300);
}

for (const [nome, h, i] of CORES) {
  const b = document.createElement("button");
  b.textContent = nome;
  b.dataset.h = h;
  b.dataset.i = i;
  b.style.cssText = `--h:${h};--i:${i}`;
  b.onclick = () => mudarAparencia({ matiz: h, intensidade: i });
  $("amostras").append(b);
}
$("matiz").oninput = (e) => mudarAparencia({ matiz: +e.target.value });
$("intensidade").oninput = (e) => mudarAparencia({ intensidade: +e.target.value });
for (const r of document.querySelectorAll("[name=modo]")) r.onchange = () => mudarAparencia({ modo: r.value });

// Avisos

let sumir;
function avisar(texto) {
  $("recado").textContent = texto;
  $("recado").hidePopover();
  $("recado").showPopover();
  clearTimeout(sumir);
  sumir = setTimeout(() => ($("recado").hidePopover()), 7000);
}

// O que dizer sobre cada mod

const numero = (n) => n.toLocaleString("pt-BR");
const mega = (b, casas = 0) => (b / 1048576).toLocaleString("pt-BR", { minimumFractionDigits: casas, maximumFractionDigits: casas });
const tempo = (s) => (s < 60 ? `${Math.max(1, Math.round(s))} s` : `${Math.floor(s / 60)} min ${Math.round(s % 60)} s`);
const instalado = (e) => e.situacao?.instalado?.commit;

function descrever(m) {
  const e = mods[m.id];
  const jogo = catalogo.jogos[m.jogo];
  if (!m.disponivel) return { curto: "Em breve", titulo: "Em breve", detalhe: "Ainda não foi publicado." };
  if (e.progresso) return { ...andamento(e.progresso), botao: "Cancelar", acao: cancelar };
  if (!e.situacao) return { curto: "Conferindo", titulo: "Conferindo", detalhe: "" };
  if (!e.pasta) {
    return {
      curto: "Falta a pasta do jogo", titulo: `Não achei a pasta do ${jogo.nome}`,
      detalhe: "Abra o jogo uma vez para ele criar a pasta, ou aponte onde ela está.",
      botao: "Escolher pasta", acao: () => escolherPasta(m.jogo),
    };
  }
  const tem = instalado(e);
  const existe = e.situacao !== "ausente";
  const jogar = { botao2: "Jogar", acao2: abrirJogo };
  if (!e.publicada) {
    if (!e.erro) return { curto: "Conferindo", titulo: "Procurando a versão publicada", detalhe: "", existe };
    return { curto: "Sem conexão", titulo: "Não deu para conferir", detalhe: e.erro, botao: "Tentar de novo", acao: conferirTudo, existe, ...(existe && jogar) };
  }
  if (!existe) return { curto: "Não instalado", titulo: "Pronto para instalar", detalhe: m.pacote_mb ? `Baixa até ${m.pacote_mb} MB.` : "", botao: "Instalar", acao: atualizar };
  if (!tem) return { curto: "Precisa conferir", titulo: "O mod está na pasta, mas não sei a versão", detalhe: "Confiro cada arquivo e baixo só o que estiver diferente.", botao: "Atualizar", acao: atualizar, existe, ...jogar };
  if (tem !== e.publicada) return { curto: "Atualização disponível", titulo: "Tem versão nova", detalhe: "Baixa só o que mudou.", botao: "Atualizar", acao: atualizar, existe, ...jogar };
  return { curto: "Atualizado", titulo: "Você está na última versão", detalhe: `Na primeira vez, marque o mod no launcher do ${jogo.nome}.`, botao: "Jogar", acao: abrirJogo, existe };
}

/** Velocidade média dos últimos 4 segundos, para o número não ficar pulando. */
function medir(e, { etapa, feito }) {
  const agora = performance.now();
  if (!etapa.startsWith("baixando")) return (e.medidas = null);
  // Uma nova tentativa recomeça a contagem.
  if (!e.medidas?.length || feito < e.medidas.at(-1)[1]) e.medidas = [];
  e.medidas.push([agora, feito]);
  while (e.medidas.length > 2 && agora - e.medidas[0][0] > 4000) e.medidas.shift();
}

function velocidade(e) {
  const m = e.medidas;
  if (!m || m.length < 2) return 0;
  const segundos = (m.at(-1)[0] - m[0][0]) / 1000;
  return segundos > 0.3 ? (m.at(-1)[1] - m[0][1]) / segundos : 0;
}

function mostrarNumeros(e) {
  const p = e.progresso;
  const baixando = !!p?.etapa.startsWith("baixando");
  $("numeros").hidden = !baixando;
  if (!baixando) return;
  const v = velocidade(e);
  const falta = Math.max(0, p.total - p.feito);
  const cerca = p.etapa === "baixando_sem_total" ? "~" : "";
  $("n-veloz").textContent = v ? `${mega(v, 1)} MB/s` : "Medindo";
  $("n-foi").textContent = `${mega(p.feito, 1)} MB`;
  $("n-falta").textContent = p.total ? `${cerca}${mega(falta, 1)} MB` : "Não sei";
  $("n-tempo").textContent = v && p.total ? `${cerca}${tempo(falta / v)}` : "Calculando";
}

function andamento({ etapa, feito, total }) {
  const pct = total ? Math.min(100, (feito / total) * 100) : 0;
  const arquivos = `${numero(feito)} de ${numero(total)} arquivos`;
  const [titulo, detalhe] = {
    inicio: ["Preparando", ""],
    conferindo: ["Conferindo o que você já tem", arquivos],
    baixando: ["Baixando", `${Math.floor(pct)}% de ${mega(total, 1)} MB`],
    baixando_sem_total: ["Baixando", total ? `Cerca de ${mega(total)} MB` : ""],
    separando: ["Conferindo o que chegou", total ? arquivos : `${numero(feito)} arquivos`],
    instalando: ["Instalando", arquivos],
  }[etapa];
  return { curto: titulo, titulo, detalhe, pct };
}

// Tela

function icone(nome) {
  const ns = "http://www.w3.org/2000/svg";
  const s = document.createElementNS(ns, "svg");
  const u = document.createElementNS(ns, "use");
  s.setAttribute("viewBox", "0 0 64 64");
  s.setAttribute("aria-hidden", "true");
  u.setAttribute("href", `#${brasao(nome)}`);
  s.append(u);
  return s;
}
const brasao = (nome) => (["lua", "coroa"].includes(nome) ? nome : "cobra");

function montarLista() {
  $("lista").replaceChildren(...catalogo.mods.map((m) => {
    const li = document.createElement("li");
    const b = document.createElement("button");
    const t = document.createElement("span");
    const nome = document.createElement("b");
    nome.textContent = m.nome;
    t.append(nome, document.createElement("span"));
    b.append(icone(m.brasao), t);
    b.onclick = () => escolher(m);
    b.dataset.id = m.id;
    li.append(b);
    return li;
  }));
}

function escolher(m) {
  atual = m;
  $("nome").textContent = m.nome;
  $("jogo").textContent = catalogo.jogos[m.jogo].nome;
  $("resumo").textContent = m.resumo;
  document.querySelector("#brasao use").setAttribute("href", `#${brasao(m.brasao)}`);
  document.querySelector("main").scrollTop = 0;
  $("lista-novidades").replaceChildren();
  $("novidades").hidden = true;
  desenhar();
  carregarNovidades(m);
}

function botao(el, texto, acao) {
  el.hidden = !texto;
  el.textContent = texto ?? "";
  el.onclick = acao ?? null;
}

const alguemAndando = () => Object.values(mods).some((e) => e.progresso);

function desenhar() {
  for (const b of $("lista").querySelectorAll("button")) {
    const m = catalogo.mods.find((x) => x.id === b.dataset.id);
    b.setAttribute("aria-current", m === atual);
    b.querySelector("span span").textContent = descrever(m).curto;
  }
  const e = mods[atual.id];
  const d = descrever(atual);
  botao($("principal"), d.botao, d.acao);
  botao($("secundario"), d.botao2, d.acao2);
  $("principal").classList.toggle("forte", !e.progresso);
  $("principal").disabled = e.cancelando || (d.acao === atualizar && alguemAndando());
  $("titulo").textContent = d.titulo;
  $("detalhe").textContent = d.detalhe;
  $("barra").hidden = !e.progresso;
  $("barra").firstElementChild.style.width = `${d.pct ?? 0}%`;
  $("barra").setAttribute("aria-valuenow", Math.round(d.pct ?? 0));
  encherEscamas(e.progresso ? d.pct : null);
  mostrarNumeros(e);
  $("ferramentas").hidden = !d.existe || !!e.progresso;
  const tem = instalado(e);
  $("versao").hidden = !tem || !!e.progresso;
  $("codigo").textContent = e.situacao?.instalado?.codigo ?? "";
}

async function carregarNovidades(m) {
  const e = mods[m.id];
  if (!m.disponivel || !m.novidades || !e.publicada) return;
  try {
    if (e.textoDe !== e.publicada) {
      e.texto = await invoke("novidades", { id: m.id, commit: e.publicada });
      e.textoDe = e.publicada;
    }
    if (m === atual) $("novidades").hidden = !mostrarNovidades($("lista-novidades"), e.texto ?? "");
  } catch { /* sem novidades, o resto do app funciona igual */ }
}

// Ações

async function lerEstado(m) {
  Object.assign(mods[m.id], await invoke("estado", { id: m.id }));
}

async function conferir(m) {
  const e = mods[m.id];
  if (e.progresso) return;
  try {
    await lerEstado(m);
    if (m === atual) desenhar();
    if (m.disponivel) e.publicada = await invoke("publicada", { id: m.id });
    e.erro = null;
  } catch (erro) {
    e.publicada = null;
    e.erro = String(erro);
  }
  desenhar();
  if (m === atual) carregarNovidades(m);
}
const conferirTudo = () => Promise.all(catalogo.mods.map(conferir));

async function atualizar(_, m = atual) {
  const e = mods[m.id];
  if (alguemAndando()) return;
  const antes = instalado(e);
  e.progresso = { etapa: "inicio", feito: 0, total: 0 };
  desenhar();
  try {
    const r = await invoke("atualizar", { id: m.id });
    e.publicada = r.commit;
    const partes = [antes === r.commit && !r.baixados ? "Tudo certo com os arquivos." : `${m.nome} atualizado.`];
    if (r.sobras) partes.push(`${numero(r.sobras)} arquivos que não são do mod foram para a pasta "sobras", ao lado dele.`);
    avisar(partes.join(" "));
  } catch (erro) {
    avisar(erro === "cancelado" ? "Cancelado. Seu mod continua como estava." : String(erro));
  }
  e.progresso = null;
  e.medidas = null;
  e.cancelando = false;
  await lerEstado(m).catch(avisar);
  desenhar();
  carregarNovidades(m);
}

function cancelar() {
  mods[atual.id].cancelando = true;
  desenhar();
  invoke("cancelar");
}

const abrirJogo = () => invoke("jogar", { id: atual.id }).then(() => avisar("Abrindo pela Steam."), avisar);

async function escolherPasta(jogo) {
  try {
    if (await invoke("escolher_pasta", { jogo })) await conferirTudo();
    mostrarPastas();
  } catch (erro) {
    avisar(String(erro));
  }
}

$("conferir").onclick = atualizar;
$("abrir-pasta").onclick = () => invoke("abrir_pasta", { id: atual.id }).catch(avisar);
$("remover").onclick = () => {
  const m = atual;
  $("t-confirmar").textContent = `Remover ${m.nome}?`;
  $("p-confirmar").textContent = "A pasta do mod será apagada. Seus saves ficam, e dá para instalar de novo quando quiser.";
  $("confirmar").returnValue = "nao";
  $("confirmar").showModal();
  $("confirmar").onclose = async () => {
    if ($("confirmar").returnValue !== "sim") return;
    await invoke("remover", { id: m.id }).then(() => avisar(`${m.nome} removido.`), avisar);
    await conferir(m);
  };
};
$("copiar").onclick = async () => {
  await navigator.clipboard.writeText($("codigo").textContent);
  $("copiar").textContent = "Copiado";
  setTimeout(() => ($("copiar").textContent = "Copiar"), 1500);
};

async function medirCaches() {
  const c = await invoke("caches", { id: atual.id });
  const por = (qual, bytes) => {
    const vazio = !bytes;
    $(`c-${qual}`).textContent = bytes === null ? "Este mod usa o cache do jogo" : vazio ? "Já está limpo" : `${mega(bytes, 1)} MB`;
    document.querySelector(`[data-qual=${qual}]`).disabled = vazio;
  };
  por("mod", c.mod);
  por("jogo", c.jogo);
}
$("limpar").onclick = () => medirCaches().then(() => $("cache").showModal(), avisar);
for (const b of document.querySelectorAll("[data-qual]")) {
  b.onclick = async () => {
    b.disabled = true;
    await invoke("limpar_cache", { id: atual.id, qual: b.dataset.qual }).catch(avisar);
    await medirCaches().catch(avisar);
  };
}
$("abrir-cores").onclick = () => $("cores").showModal();
$("abrir-ajustes").onclick = () => { mostrarPastas(); $("ajustes").showModal(); };
$("automatico").onchange = (ev) => {
  config.automatico = ev.target.checked;
  invoke("salvar_automatico", { ligado: config.automatico }).catch(avisar);
};

function mostrarPastas() {
  $("pastas").replaceChildren(...Object.entries(catalogo.jogos).map(([id, j]) => {
    const div = document.createElement("div");
    div.className = "pasta";
    const nome = document.createElement("b");
    nome.textContent = `Pasta do ${j.nome}`;
    const onde = document.createElement("span");
    onde.textContent = Object.values(mods).find((e, i) => catalogo.mods[i].jogo === id && e.pasta)?.pasta ?? "Não encontrada";
    const b = document.createElement("button");
    b.textContent = "Trocar";
    b.onclick = () => escolherPasta(id);
    div.append(nome, onde, b);
    return div;
  }));
}

async function procurarAppNovo() {
  const v = await invoke("versao_nova").catch(() => null);
  if (!v) return;
  const b = $("app-novo");
  b.textContent = `Atualizar o Covil para a ${v}`;
  b.hidden = false;
  b.onclick = async () => {
    b.disabled = true;
    b.textContent = "Baixando o Covil novo";
    await invoke("atualizar_app").catch((erro) => {
      avisar(String(erro));
      b.disabled = false;
      b.textContent = `Atualizar o Covil para a ${v}`;
    });
  };
}

// Início

const inicio = await invoke("iniciar");
({ config, catalogo } = inicio);
for (const m of catalogo.mods) mods[m.id] = {};
$("automatico").checked = config.automatico;
$("sobre").textContent = `Covil das Cobras ${inicio.versao}`;
pintar();
desenharEscamas($("escamas"));
montarLista();
await listen("progresso", ({ payload }) => {
  const e = mods[payload.id];
  if (!e?.progresso) return;
  medir(e, payload);
  e.progresso = payload;
  desenhar();
});
escolher(catalogo.mods[0]);
await conferirTudo();
if (config.automatico) {
  for (const m of catalogo.mods) {
    const e = mods[m.id];
    if (instalado(e) && e.publicada && instalado(e) !== e.publicada && !e.jogo_aberto) await atualizar(null, m);
  }
}
procurarAppNovo();
setInterval(conferirTudo, 10 * 60 * 1000);
