#!/usr/bin/env bash
# Build the English docs into site/, then each locale into site/<locale>/.
# Each locale starts from a copy of the English docs, overlaid with any translated
# pages committed under i18n/<locale>/docs/.
set -euo pipefail

# A new locale also needs mkdocs.<locale>.yml and an extra.alternate entry in mkdocs.yml.
locales=(zh es)
read -ra zensical <<<"${ZENSICAL:-uv run --isolated --no-project --with zensical python -m zensical}"

cd "$(dirname "$0")/.."
rm -rf site build/i18n

# Locale builds live in site/<locale>/, one level below the English site.
link_env=(I18N_LINK_EN=../index.html)
for locale in "${locales[@]}"; do
  link_env+=("I18N_LINK_${locale^^}=../$locale/")
done

"${zensical[@]}" build
for locale in "${locales[@]}"; do
  mkdir -p "build/i18n/$locale"
  cp -r docs "build/i18n/$locale/docs"
  if [[ -d "i18n/$locale/docs" ]]; then
    orphans=$(comm -13 <(cd docs && find . -type f | sort) \
      <(cd "i18n/$locale/docs" && find . -type f | sort))
    if [[ -n "$orphans" ]]; then
      echo "error: i18n/$locale/docs has pages with no English source:" >&2
      echo "$orphans" >&2
      exit 1
    fi
    cp -r "i18n/$locale/docs/." "build/i18n/$locale/docs/"
  fi
  env "${link_env[@]}" "${zensical[@]}" build -f "mkdocs.$locale.yml"
  grep -q "<html lang=\"$locale\"" "site/$locale/index.html" ||
    { echo "error: site/$locale/index.html does not have lang=$locale" >&2; exit 1; }
done
