/**
 * One pause button for all moving figures (.chr-moves), at the end of each
 * caption. The choice is remembered. Figures out of sight stand still.
 *
 * page.js loads this file on the pages that have such a figure.
 */
(function () {
  "use strict";

  const KEY = "chronon-figures-paused";
  const ICON = `<svg viewBox="0 0 12 12" aria-hidden="true"><path class="chr-pause__bars" d="M2 1h3v10H2zM7 1h3v10H7z"/><path class="chr-pause__play" d="M2.5 .8 11 6l-8.5 5.2z"/></svg>`;
  const root = document.documentElement;
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");

  /* Storage can be blocked. The button then works for this visit. */
  let paused = false;
  try { paused = localStorage.getItem(KEY) === "1"; } catch (_) {}

  const watcher = new IntersectionObserver((entries) => {
    for (const entry of entries) entry.target.classList.toggle("is-away", !entry.isIntersecting);
  }, { rootMargin: "100px" });

  function show() {
    root.classList.toggle("chr-paused", paused);
    const label = paused ? "Play the moving figures" : "Pause the moving figures";
    for (const button of document.querySelectorAll(".chr-pause")) {
      button.setAttribute("aria-label", label);
      button.title = label;
    }
  }

  function toggle() {
    paused = !paused;
    try { localStorage.setItem(KEY, paused ? "1" : "0"); } catch (_) {}
    if (!paused) {
      for (const figure of document.querySelectorAll(".chr-moves.is-still")) figure.classList.remove("is-still");
    }
    show();
  }

  function setup() {
    if (reduced.matches) return;
    for (const figure of document.querySelectorAll(".chr-moves:not(:has(.chr-pause))")) {
      const caption = figure.querySelector("figcaption");
      if (!caption) continue;
      figure.classList.toggle("is-still", paused);
      const button = document.createElement("button");
      button.type = "button";
      button.className = "chr-pause";
      button.innerHTML = ICON;
      button.addEventListener("click", toggle);
      caption.append(button);
      watcher.observe(figure);
    }
    show();
  }

  reduced.addEventListener("change", setup);
  if (typeof document$ !== "undefined") document$.subscribe(setup);
  else setup();
})();
