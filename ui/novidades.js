// Mostra um CHANGELOG.md simples: títulos "##", listas "-" e listas dentro de listas.
// Tudo entra como texto, nunca como HTML.

const limpar = (t) => t.replace(/\[([^\]]+)\]\([^)]*\)/g, "$1").replace(/[*`]{1,2}([^*`]+)[*`]{1,2}/g, "$1");

function criar(tag, texto) {
  const el = document.createElement(tag);
  if (texto) el.textContent = limpar(texto);
  return el;
}

/** Devolve false se não houver nada para mostrar. */
export function mostrarNovidades(onde, texto) {
  const partes = texto.split(/^## /m).slice(1).map((s) => s.split(/\r?\n/));
  const cheias = partes.filter((l) => l.slice(1).some((x) => x.trim())).slice(0, 8);
  onde.replaceChildren(...cheias.map(([titulo, ...linhas], n) => {
    const d = document.createElement("details");
    d.open = n === 0;
    const ul = criar("ul");
    let ultimo;
    for (const linha of linhas) {
      const [, recuo, item] = linha.match(/^(\s*)[-*] (.*)/) ?? [];
      if (item && recuo && ultimo) {
        if (ultimo.lastElementChild?.tagName !== "UL") ultimo.append(criar("ul"));
        ultimo.lastElementChild.append(criar("li", item));
      } else if (item || linha.trim()) {
        ultimo = criar("li", item ?? linha.replace(/^#+ /, "").trim());
        ul.append(ultimo);
      }
    }
    d.append(criar("summary", titulo), ul);
    return d;
  }));
  return cheias.length > 0;
}
