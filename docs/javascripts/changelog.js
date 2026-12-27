/**
 * The changelog page: a chart of all releases, buttons that show one kind of
 * change, and the date apart from the version. Everything is counted from the
 * page itself, so CHANGELOG.md needs no extra work.
 *
 * page.js loads this file on the page with a .chr-log.
 */
(function () {
  "use strict";

  /* The usual headings first. Any other heading in the file joins them. */
  const news = ["Added", "Changed", "Performance"];
  const fixes = ["Fixed"];
  const kinds = () => [...news, ...fixes];

  const sum = (numbers) => numbers.reduce((total, n) => total + n, 0);
  const count = (release, group) => sum(group.map((kind) => release.counts[kind] ?? 0));

  function element(tag, className, ...content) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    node.append(...content);
    return node;
  }

  /* ------------------------------------------------------------- Releases */

  /* The releases move into the log. The introduction is for readers of the file. */
  function collect(log) {
    let release = false;
    for (const node of [...log.parentNode.children]) {
      if (node === log) return;
      release ||= node.tagName === "H2";
      if (release) log.append(node);
      else if (node.tagName === "P") node.remove();
    }
  }

  function dateElement(date) {
    const text = new Date(`${date}T00:00:00Z`).toLocaleDateString("en", {
      day: "numeric", month: "short", year: "numeric", timeZone: "UTC",
    });
    const time = element("time", "", text);
    time.dateTime = date;
    return time;
  }

  /* "[1.2.0] - 2026-01-31" becomes "1.2.0 31 Jan 2026", here and in the menu. */
  function readHeading(heading) {
    const label = heading.firstChild;
    const date = label.textContent.match(/\d{4}-\d{2}-\d{2}/)?.[0];
    const version = label.textContent.replace(date, "").replace(/[[\]()]/g, "").replace(/[\s\p{Pd}]+$/u, "");
    const parts = () => (date ? [version, " ", dateElement(date)] : [version]);
    label.replaceWith(...parts());
    for (const entry of document.querySelectorAll(`.md-nav__link[href$="#${heading.id}"] .md-ellipsis`)) {
      entry.replaceChildren(...parts());
    }
    return { id: heading.id, version, date, counts: {} };
  }

  /* One section for each release, with one block for each kind of change. */
  function split(log) {
    const releases = [];
    let release, block;
    for (const node of [...log.children]) {
      if (node.tagName === "H2") {
        block = element("section", "cl-release");
        node.before(block);
        release = { ...readHeading(node), section: block };
        releases.push(release);
      } else if (node.tagName === "H3" && release) {
        const kind = node.firstChild.textContent.trim();
        if (!kinds().includes(kind)) news.push(kind);
        release.counts[kind] ??= 0;
        block = element("div", "cl-block");
        block.dataset.kind = kind;
        release.section.append(block);
      } else if (node.tagName === "UL" && block?.dataset.kind) {
        release.counts[block.dataset.kind] += node.children.length;
      }
      block?.append(node);
    }
    return releases;
  }

  /* ---------------------------------------------------------------- Chart */

  function ray(release, unit) {
    const link = element("a");
    const parts = kinds().filter((kind) => release.counts[kind]).map((kind) => `${release.counts[kind]} ${kind.toLowerCase()}`);
    link.href = `#${release.id}`;
    link.title = [release.version, ...parts].join(", ");
    link.setAttribute("aria-label", link.title);
    for (const group of [news, fixes]) {
      const side = element("span", "cl-side");
      for (const kind of group) {
        if (!release.counts[kind]) continue;
        const bar = element("i");
        bar.dataset.kind = kind;
        bar.style.height = `${release.counts[kind] * unit}px`;
        side.append(bar);
      }
      link.append(side);
    }
    return element("li", "", link);
  }

  /* A whole number of pixels for each change keeps all bars sharp and to scale. */
  function chart(releases) {
    const above = Math.max(...releases.map((release) => count(release, news)));
    const below = Math.max(...releases.map((release) => count(release, fixes)));
    const unit = Math.max(1, Math.floor(180 / (above + below)));
    const list = element("ol", "cl-chart", ...releases.map((release) => ray(release, unit)).reverse());
    list.style.setProperty("--rows", `${above * unit}px ${below * unit}px`);
    return list;
  }

  function ends(releases) {
    const oldest = releases.findLast((release) => release.date) ?? releases.at(-1);
    return element("div", "cl-ends",
      element("span", "", oldest.version),
      element("span", "", "One ray per release: new work above the line, fixes below"),
      element("span", "", releases[0].version));
  }

  /* -------------------------------------------------------------- Buttons */

  function filter(log, releases) {
    const buttons = element("div", "cl-filter");
    buttons.setAttribute("role", "group");
    buttons.setAttribute("aria-label", "Show one kind of change");

    function choose(chosen) {
      const isOther = (kind) => chosen !== "All" && kind !== chosen;
      for (const button of buttons.children) button.setAttribute("aria-pressed", String(button.value === chosen));
      for (const bar of log.querySelectorAll(".cl-side i")) bar.classList.toggle("is-dim", isOther(bar.dataset.kind));
      for (const block of log.querySelectorAll(".cl-block")) block.hidden = isOther(block.dataset.kind);
      for (const { section, counts } of releases) section.hidden = chosen !== "All" && !counts[chosen];
    }

    for (const kind of ["All", ...kinds()]) {
      const total = sum(releases.map((release) => count(release, kind === "All" ? kinds() : [kind])));
      const button = element("button", "", kind, element("span", "", String(total)));
      button.type = "button";
      button.value = kind;
      button.dataset.kind = kind;
      button.setAttribute("aria-label", `${kind}, ${total}`);
      button.addEventListener("click", () => choose(kind));
      buttons.append(button);
    }
    return { buttons, choose };
  }

  /* A link to a release that the buttons hide shows everything again. */
  document.addEventListener("click", (event) => {
    const link = event.target.closest?.("a[href*='#']");
    const target = link && document.getElementById(decodeURIComponent(link.hash.slice(1)));
    if (target?.closest(".chr-log [hidden]")) document.querySelector(".cl-filter button").click();
  }, true);

  /* ----------------------------------------------------------------- Page */

  function build() {
    const log = document.querySelector(".chr-log:not(.is-ready)");
    if (!log) return;
    log.classList.add("is-ready");
    collect(log);
    const releases = split(log);
    if (!releases.length) return;

    const { buttons, choose } = filter(log, releases);
    log.prepend(element("div", "cl-head", chart(releases), ends(releases), buttons));
    choose("All");

    /* The page grew above the release that the address names. */
    if (location.hash) document.getElementById(decodeURIComponent(location.hash.slice(1)))?.scrollIntoView();
  }

  if (typeof document$ !== "undefined") document$.subscribe(build);
  else build();
})();
