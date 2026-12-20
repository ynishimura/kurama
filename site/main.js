const $ = selector => document.querySelector(selector);
const japanese = new URLSearchParams(location.search).get("lang") === "ja";
const t = (en, ja) => japanese ? ja : en;

if (japanese) {
  document.documentElement.lang = "ja";
  document.title = "Kurama 鞍馬 — ターミナルと AI エージェントから AWS、API、データを扱う CLI";
  document.querySelectorAll("[data-ja]").forEach(el => { el.textContent = el.dataset.ja; });
  const language = $(".language");
  language.textContent = "English";
  language.lang = language.hreflang = "en";
  language.href = "?lang=en";
  $(".readme").href = "https://github.com/ynishimura/kurama/blob/main/README.ja.md";
  $(".guide").href = $(".readme").href + "#インストール";
}

const menu = $("#menu");
const closeMenu = () => menu.setAttribute("aria-expanded", "false");
menu.onclick = () => menu.setAttribute("aria-expanded", menu.getAttribute("aria-expanded") !== "true");
$("#nav").onclick = closeMenu;
document.addEventListener("keydown", event => {
  if (event.key === "Escape" && menu.getAttribute("aria-expanded") === "true") {
    closeMenu();
    menu.focus();
  }
});
const shadeHeader = () => $(".top").classList.toggle("scrolled", scrollY > 20);
window.addEventListener("scroll", shadeHeader, { passive: true });
shadeHeader();

function label(button, text) {
  button.title = text;
  button.setAttribute("aria-label", text);
}

let feedbackTimer;
async function copy(text) {
  const feedback = $("#feedback");
  try {
    await navigator.clipboard.writeText(text);
    feedback.textContent = t("Command copied", "コマンドをコピーしました");
  } catch {
    window.prompt(t("Copy command", "コマンドをコピー"), text);
  }
  clearTimeout(feedbackTimer);
  feedbackTimer = setTimeout(() => { feedback.textContent = ""; }, 1800);
}
for (const button of document.querySelectorAll(".snippet")) {
  const text = button.querySelector("code").textContent;
  label(button, t("Copy ", "コピー　") + text);
  button.onclick = () => copy(text);
}

// Recorded examples only. The page never runs the commands.
const scenes = {
  api: {
    question: t("Which GitHub account am I using?", "いま使っている GitHub アカウントは？"),
    command: "kurama api github /user --jq '{login, public_repos}'",
    output: '{"login":"akari","public_repos":28}',
    note: t("Kurama adds the token to the request. The agent sees the two fields you selected.",
      "Kurama がリクエストにトークンを付け、指定した 2 項目をエージェントに返します。"),
  },
  aws: {
    question: t("Which AWS account does the dev role belong to?", "dev ロールの AWS アカウントは？"),
    command: "kurama exec dev -- aws sts get-caller-identity --query Account --output text",
    output: "123456789012",
    note: t("The AWS CLI receives the role credentials in its environment. Your shell stays unchanged.",
      "AWS CLI の環境変数にロールの認証情報を渡します。元のシェルの環境は変わりません。"),
  },
  sql: {
    question: t("What is the total for shipped orders?", "発送済みの注文金額の合計は？"),
    command: `kurama data orders.csv --query "SELECT sum(amount) AS shipped FROM data WHERE status = 'shipped'"`,
    output: "shipped\n32600",
    note: t("DuckDB reads the CSV locally. You can use the same SQL on JSONL and Parquet files.",
      "DuckDB が手元の CSV を読み取ります。同じ SQL で JSONL や Parquet も集計できます。"),
  },
};
const buttons = [...document.querySelectorAll("[data-scene]")];
const reduced = matchMedia("(prefers-reduced-motion: reduce)");
const motion = $("#motion");
const cursor = $(".cursor");
let current = 0;
let paused = reduced.matches;
let cycle = !paused;
let visible = false;
let typed = 0;
let timer;

function highlight(node, text) {
  const pieces = text.split(/(kurama|--[\w-]+|"[^"]*"|'[^']*'|\b\d+\b)/g);
  node.replaceChildren(...pieces.map((part, index) => {
    if (index % 2 === 0) return part;
    const token = document.createElement("em");
    token.className = part.startsWith("--") ? "flag" : part === "kurama" ? "" : "value";
    token.textContent = part;
    return token;
  }));
}

function scene() {
  return scenes[buttons[current].dataset.scene];
}

function renderScene() {
  clearTimeout(timer);
  const { command, output } = scene();
  const done = typed > command.length;
  highlight($("#command"), command.slice(0, typed));
  highlight($("#output"), done ? output : "");
  $("#prompt").hidden = !done;
  (done ? $("#prompt") : $("#command")).after(cursor);
  if (!visible || paused) return;
  if (!done) {
    timer = setTimeout(() => { typed++; renderScene(); }, typed === command.length ? 380 : 32);
  } else if (cycle) {
    timer = setTimeout(() => select((current + 1) % buttons.length), 5200);
  }
}

function select(index) {
  current = index;
  buttons.forEach((button, i) => button.setAttribute("aria-pressed", i === current));
  const { command, question, note } = scene();
  const verb = command.split(" ")[1];
  $(".comment").textContent = "# " + question;
  $(".caption p").textContent = note;
  $(".caption a").href = "commands.html#cmd-" + verb;
  $(".caption a").firstChild.textContent = "kurama " + verb + " ";
  typed = paused ? command.length + 1 : 7;
  renderScene();
}

function setMotion() {
  document.body.classList.toggle("still", paused || !visible);
  motion.querySelector("use").setAttribute("href", paused ? "#play" : "#pause");
  label(motion, paused ? t("Play animations", "アニメーションを再生") : t("Pause animations", "アニメーションを一時停止"));
  renderScene();
}
buttons.forEach((button, index) => {
  button.onclick = () => { cycle = false; select(index); };
});
motion.onclick = () => {
  paused = !paused;
  if (!paused && typed > scene().command.length) {
    cycle = true;
    typed = 0;
  }
  setMotion();
};
label($("#restart"), t("Replay example", "もう一度見る"));
$("#restart").onclick = () => {
  paused = cycle = false;
  typed = 0;
  setMotion();
};
label($("#copy-demo"), t("Copy command", "コマンドをコピー"));
$("#copy-demo").onclick = () => copy(scene().command);
reduced.onchange = () => {
  paused = reduced.matches;
  cycle = !paused;
  select(current);
  setMotion();
};
select(0);
new IntersectionObserver(([entry]) => {
  visible = entry.isIntersecting;
  setMotion();
}).observe($("#watch"));

// A breeze across the ridge. CSS handles the flight and reduced motion.
for (let i = 0; i < 18; i++) {
  const leaf = document.createElement("i");
  leaf.style.setProperty("--x", (45 + Math.random() * 80) + "%");
  leaf.style.setProperty("--size", (4 + Math.random() * 13) + "px");
  leaf.style.setProperty("--time", (9 + Math.random() * 10) + "s");
  leaf.style.setProperty("--delay", (-Math.random() * 16) + "s");
  $(".leaves").append(leaf);
}

// Load a recording only after the visitor opts in. The dialog can also
// enlarge the still frame, including for people who prefer reduced motion.
const dialog = $("dialog");
const still = $("#enlarge img");
const recording = $("#recording");
let view = "home";
label($("#enlarge"), t("Enlarge screenshot", "画面を拡大"));
label($("dialog button"), t("Close", "閉じる"));
for (const button of document.querySelectorAll("[data-view]")) {
  button.onclick = () => {
    $(".choices [aria-pressed=true]").setAttribute("aria-pressed", "false");
    button.setAttribute("aria-pressed", "true");
    view = button.dataset.view;
    still.src = "assets/kurama-" + view + ".png";
    still.alt = button.querySelector("strong").textContent;
    recording.hidden = view === "db";
  };
}
function showPreview(url) {
  const image = dialog.querySelector("img");
  image.src = url;
  image.alt = still.alt;
  dialog.showModal();
}
$("#enlarge").onclick = () => showPreview(still.src);
recording.onclick = () => showPreview("assets/kurama-" + (view === "home" ? "tui" : view) + ".gif");
dialog.onclick = event => { if (event.target === dialog) dialog.close(); };
dialog.onclose = () => dialog.querySelector("img").removeAttribute("src");
