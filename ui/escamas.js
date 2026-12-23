// O fundo de escamas da capa. Durante um download, elas acendem da esquerda para a
// direita conforme o andamento.
const L = 46, A = 27;
let svg, escamas = [];

function montar() {
  const { width, height } = svg.getBoundingClientRect();
  if (!width) return;
  const ns = "http://www.w3.org/2000/svg";
  escamas = [];
  // De baixo para cima, para cada fileira cobrir a de baixo.
  for (let l = Math.ceil(height / A) + 1; l >= -1; l--) {
    for (let c = -1; c <= width / L + 1; c++) {
      const x = c * L + (l % 2 ? L / 2 : 0), y = l * A;
      const p = document.createElementNS(ns, "path");
      p.setAttribute("d", `M${x} ${y}c0 ${A * 1.1} ${L * 0.3} ${A * 1.55} ${L / 2} ${A * 2}c${L * 0.2} ${-A * 0.45} ${L / 2} ${-A * 0.9} ${L / 2} ${-A * 2}z`);
      // Variação fixa por posição: a pele não "pisca" ao redimensionar.
      const acaso = Math.abs(Math.sin(l * 12.9898 + c * 78.233) * 43758.5453) % 1;
      p.style.setProperty("--v", (acaso * 0.06).toFixed(3));
      escamas.push([x + l * 6, p]);
    }
  }
  svg.replaceChildren(...escamas.map(([, p]) => p));
  escamas.sort((a, b) => a[0] - b[0]);
}

export function desenharEscamas(el) {
  svg = el;
  let espera;
  new ResizeObserver(() => {
    clearTimeout(espera);
    espera = setTimeout(montar, escamas.length ? 120 : 0);
  }).observe(svg);
}

/** pct de 0 a 100, ou null quando não há nada em andamento. */
export function encherEscamas(pct) {
  if (!svg) return;
  svg.classList.toggle("andando", pct !== null);
  const ate = pct === null ? 0 : (pct / 100) * escamas.length;
  escamas.forEach(([, p], i) => p.classList.toggle("cheia", i < ate));
}
