// All guide content is local. Keep the original text nodes, never parse search text as HTML.
const search = document.getElementById("search");
const clear = document.getElementById("clear");
const result = document.getElementById("result");
const sections = [...document.querySelectorAll("section")];
const topics = sections.flatMap(section => [...section.querySelectorAll("details")].map(item => ({
  item,
  text: [section.querySelector("h2").textContent, item.dataset.keywords, item.textContent]
    .join(" ").toLowerCase(),
})));

function words(query) {
  return [...new Set(query.trim().toLowerCase().split(/\s+/).filter(Boolean))];
}

function searchPattern(term) {
  // "AI 변경" should match "AI를", without picking up "failed" or "main".
  if (term === "ai") return "\\bai\\b";
  return term.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function highlight(item, pattern) {
  const walker = document.createTreeWalker(item, NodeFilter.SHOW_TEXT);
  const nodes = [];
  while (walker.nextNode()) nodes.push(walker.currentNode);
  for (const node of nodes) {
    const value = node.data;
    const fragment = document.createDocumentFragment();
    let offset = 0;
    for (const match of value.matchAll(pattern)) {
      const mark = document.createElement("mark");
      mark.textContent = match[0];
      fragment.append(value.slice(offset, match.index), mark);
      offset = match.index + match[0].length;
    }
    if (offset) {
      fragment.append(value.slice(offset));
      node.replaceWith(fragment);
    }
  }
}

let browsing;
function filter() {
  const terms = words(search.value).map(searchPattern);
  const tests = terms.map(source => new RegExp(source, "i"));
  const active = terms.length > 0;
  if (active && !browsing) browsing = topics.map(({ item }) => item.open);
  const pattern = active && new RegExp(terms.join("|"), "gi");
  let count = 0;
  topics.forEach(({ item, text }, i) => {
    for (const mark of item.querySelectorAll("mark")) mark.replaceWith(mark.textContent);
    item.normalize();
    item.hidden = !tests.every(test => test.test(text));
    if (item.hidden) return;
    if (active) {
      item.open = true;
      highlight(item, pattern);
    } else if (browsing) {
      item.open = browsing[i];
    }
    count++;
  });
  if (!active) browsing = undefined;
  for (const section of sections) section.hidden = !section.querySelector("details:not([hidden])");
  document.querySelector("nav").hidden = active;
  clear.hidden = !search.value;
  result.textContent = !active ? "" : count ? count + "개" : "검색 결과가 없습니다. 다른 단어로 검색해 보세요.";
  window.scrollTo(0, 0);
}

function reset() {
  search.value = "";
  filter();
  search.focus();
}

search.addEventListener("input", filter);
clear.addEventListener("click", reset);
document.addEventListener("keydown", event => {
  if (event.isComposing || event.ctrlKey || event.metaKey || event.altKey) return;
  if (event.key === "/" && event.target !== search) {
    event.preventDefault();
    search.focus();
  } else if (event.key === "Escape" && search.value) {
    event.preventDefault();
    reset();
  }
});

// Print the complete guide, then return to the same search and expanded topics.
let saved;
window.addEventListener("beforeprint", () => {
  if (saved) return;
  saved = [...sections, ...topics.map(t => t.item)].map(element => {
    const state = { element, hidden: element.hidden, open: element.open };
    element.hidden = false;
    if ("open" in element) element.open = true;
    return state;
  });
});
window.addEventListener("afterprint", () => {
  for (const { element, hidden, open } of saved || []) {
    element.hidden = hidden;
    if ("open" in element) element.open = open;
  }
  saved = undefined;
});
document.getElementById("print").addEventListener("click", () => window.print());
