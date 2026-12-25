const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);
let lastReport = null;

function esc(value) {
  return String(value).replace(/[&<>"']/g, (c) => (
    { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]
  ));
}

function setBusy(busy) {
  $("start").disabled = busy;
  $("export").disabled = busy || !lastReport;
}

function renderList(title, items) {
  if (!items || items.length === 0) return "";
  const rows = items.map((i) => `<li><a href="${esc(i)}" target="_blank" rel="noopener">${esc(i)}</a></li>`).join("");
  return `<details><summary>${esc(title)} (${items.length})</summary><ul>${rows}</ul></details>`;
}

function render(report) {
  const results = $("results");
  results.innerHTML = report.pages.map((page) => `
    <article class="card">
      <h2>${esc(page.title || "(no title)")}</h2>
      <a href="${esc(page.url)}" target="_blank" rel="noopener">${esc(page.url)}</a>
      ${page.text !== null && page.text !== undefined
        ? `<details><summary>Text</summary><pre>${esc(page.text)}</pre></details>` : ""}
      ${renderList("Images", page.images)}
      ${renderList("Videos", page.videos)}
      ${renderList("Links", page.links)}
    </article>
  `).join("");

  if (report.errors.length) {
    results.innerHTML += `
      <article class="card errors">
        <h2>Errors (${report.errors.length})</h2>
        <ul>${report.errors.map((e) => `<li>${esc(e)}</li>`).join("")}</ul>
      </article>`;
  }
}

listen("crawl-progress", (event) => {
  const { done, max, current } = event.payload;
  $("status").textContent = `Crawling ${done + 1}/${max}: ${current}`;
});

$("crawl-form").addEventListener("submit", async (event) => {
  event.preventDefault();

  const options = {
    startUrl: $("url").value.trim(),
    maxPages: Number($("max-pages").value),
    delayMs: Number($("delay").value),
    sameDomainOnly: $("same-domain").checked,
    extractText: $("opt-text").checked,
    extractImages: $("opt-images").checked,
    extractVideos: $("opt-videos").checked,
    extractLinks: $("opt-links").checked,
  };

  setBusy(true);
  $("results").innerHTML = "";
  $("status").textContent = "Starting...";

  try {
    lastReport = await invoke("start_crawl", { options });
    render(lastReport);
    $("status").textContent =
      `Done: ${lastReport.pages.length} page(s), ${lastReport.errors.length} error(s).`;
  } catch (err) {
    $("status").textContent = `Error: ${err}`;
  } finally {
    setBusy(false);
  }
});

$("export").addEventListener("click", () => {
  if (!lastReport) return;
  const blob = new Blob([JSON.stringify(lastReport, null, 2)], { type: "application/json" });
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = "spidercrawl-results.json";
  a.click();
  URL.revokeObjectURL(a.href);
});
