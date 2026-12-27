/**
 * What every page needs: short inline code stays on one line, wide tables get
 * labels for a phone, and the other scripts load where something uses them.
 */
(function () {
  "use strict";

  const folder = document.currentScript.src.replace(/page\.js.*$/, "");
  const scripts = new Map([
    [".flamegraph-embed", "flamegraph-embed.js"],
    [".chr-moves", "figures.js"],
    [".chr-log", "changelog.js"],
  ]);

  function loadScripts() {
    for (const [selector, file] of scripts) {
      if (!document.querySelector(selector)) continue;
      const script = document.createElement("script");
      script.src = folder + file;
      document.head.append(script);
      scripts.delete(selector);
    }
  }

  /* A browser breaks "--native" after its hyphens. extra.css prevents it for this class. */
  function keepCodeWhole() {
    for (const code of document.querySelectorAll(".md-content :not(pre) > code")) {
      if (!code.children.length && code.textContent.length <= 28) code.classList.add("chr-whole");
    }
  }

  /* On a phone, extra.css shows each row of a wide text table as a block. The
     column headings are then gone, so every cell carries its own. */
  function labelCells(table) {
    const heads = Array.from(table.querySelectorAll("thead th"), (th) => th.textContent.trim());
    const cells = Array.from(table.querySelectorAll("tbody td"));
    const hasText = cells.some((td) => td.cellIndex > 0 && td.textContent.length > 24);
    if (heads.length < 3 || !(hasText || heads.indexOf("Description") > 0)) return;
    table.dataset.chrStack = "";

    /* A number or a repeated value says little without its heading. */
    const firsts = cells.filter((td) => td.cellIndex === 0).map((td) => td.textContent.trim());
    const labelFirst = new Set(firsts).size < firsts.length || firsts.some((text) => /^\d/.test(text));
    for (const td of cells) {
      const head = heads[td.cellIndex];
      if (!head || head === "Description" || head === "Summary") continue;
      if (td.cellIndex === 0 && !labelFirst) continue;
      const open = /\s*(…|\.\.\.)$/;
      td.dataset.label = open.test(head) ? head.replace(open, " ") : head + (head.endsWith("?") ? " " : ": ");
    }
  }

  function setup() {
    loadScripts();
    keepCodeWhole();
    document.querySelectorAll(".md-content table:not([class])").forEach(labelCells);
  }

  /* The theme swaps the page without a reload and announces each one here. */
  if (typeof document$ !== "undefined") document$.subscribe(setup);
  else if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", setup);
  else setup();
})();
