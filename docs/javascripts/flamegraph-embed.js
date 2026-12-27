/**
 * Flamegraphs embedded as <object>: each one gets the height of its drawing and
 * the background and text colours of the page. The flames keep their own.
 *
 * page.js loads this file on the pages that have such a flamegraph.
 */
(function () {
  "use strict";

  const SCHEME = "data-md-color-scheme";
  const STYLE_ID = "chronon-theme";

  /* The text in the frames stays dark, for contrast on the bright bars. */
  const css = (background, text) => `
    #background stop { stop-color: ${background}; }
    rect[fill='url(#background)'] { fill: ${background}; }
    #title, #subtitle, #details, #unzoom, #search, #matched {
      fill: ${text} !important;
      font-family: Inter, system-ui, sans-serif;
    }
    #frames > *:hover { stroke: ${text}; }
    #title { font-size: 14px; font-weight: 600; }
    #subtitle, #search { opacity: .78; }
    #search:hover, #search.show { opacity: 1; }
    /* On a phone the title would run into the search button. The caption names the graph. */
    @media (max-width: 480px) { #title { display: none; } }
  `;
  const LIGHT = css("#f7f6f2", "#182434");
  const DARK = css("#151f2f", "#d3d9e6");

  const embeds = () => document.querySelectorAll(".flamegraph-embed .flamegraph-svg");

  /* The drawing, or nothing while it loads: it takes its final size at the end. */
  function drawing(embed) {
    const inner = embed.contentDocument;
    return inner?.readyState === "complete" ? inner.querySelector("svg") : null;
  }

  function paint(embed) {
    const svg = drawing(embed);
    if (!svg) return;
    let style = svg.ownerDocument.getElementById(STYLE_ID);
    if (!style) {
      style = svg.ownerDocument.createElementNS("http://www.w3.org/2000/svg", "style");
      style.id = STYLE_ID;
      svg.append(style);
    }
    style.textContent = document.body.getAttribute(SCHEME) === "slate" ? DARK : LIGHT;
  }

  function fit(embed) {
    const height = drawing(embed)?.getBoundingClientRect().height;
    if (height > 0) embed.style.height = `${height}px`;
    return height > 0;
  }

  /* The load event can come before the drawing has a size, so try for 4 s. */
  function start(embed, tries = 40) {
    paint(embed);
    if (!fit(embed) && tries > 1) setTimeout(start, 100, embed, tries - 1);
  }

  function setup() {
    for (const embed of embeds()) {
      if (embed.dataset.chrononInitialized) continue;
      embed.dataset.chrononInitialized = "true";
      embed.addEventListener("load", () => start(embed));
      start(embed);
    }
  }

  new MutationObserver(() => embeds().forEach(paint))
    .observe(document.body, { attributes: true, attributeFilter: [SCHEME] });

  let timer;
  addEventListener("resize", () => {
    clearTimeout(timer);
    timer = setTimeout(() => embeds().forEach(fit), 150);
  });

  if (typeof document$ !== "undefined") document$.subscribe(setup);
  else setup();
})();
