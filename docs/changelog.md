---
description: "What changed in each release of Chronon."
---

<style>
/* changelog.js rebuilds this page. Until then, one second at most, the text is hidden, so that nothing jumps. */
@media (scripting: enabled) {
  .md-content__inner:has(> .chr-log:not(.is-ready)) > :not(h1, .md-content__button),
  .md-main__inner:has(.chr-log:not(.is-ready)) .md-sidebar--secondary { animation: chr-wait 1s steps(1); }
}
@keyframes chr-wait { from, to { visibility: hidden; } }
</style>

--8<-- "CHANGELOG.md"

<div class="chr-log"></div>
