# Self-hosted fonts

Served at `/fonts/`. Loaded only via `src/styles/_fonts.scss` (imported from
`src/styles.scss`); no third-party requests at page load (T0.9).

| Family | Upstream version | Source | License (SPDX) |
| --- | --- | --- | --- |
| Roboto (variable, 300-500; 9 subset files) | v51 | https://fonts.googleapis.com/css2?family=Roboto:wght@300;400;500&display=swap | Apache-2.0 |
| Material Symbols Outlined (variable, full) | v391 | https://fonts.googleapis.com/css2?family=Material+Symbols+Outlined:opsz,wght,FILL,GRAD@20..48,100..700,0..1,-50..200&display=block | Apache-2.0 |

The full 4 MB Material Symbols Outlined font is committed on purpose: the icon
names the app shell will use are not known until T1.10, and a partial subset
renders a missing icon as its ligature text.

## Committed files

Nine Roboto subset files (`cyrillic-ext`, `cyrillic`, `greek-ext`, `greek`,
`math`, `symbols`, `vietnamese`, `latin-ext`, `latin`) — one variable file per
subset, shared by weights 300/400/500 — plus the full Material Symbols
Outlined file. Pinned SHA-256 sums are recorded in `SELF_HOST_FONTS_PLAN.md`.

## Reproducing

Vendor the files (Google serves woff2 only to a modern browser User-Agent):

```sh
cd frontend/public/fonts
UA='Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36'
while read -r url; do curl -fsS -A "$UA" -O "$url"; done <<'EOF'
https://fonts.gstatic.com/s/roboto/v51/KFO7CnqEu92Fr1ME7kSn66aGLdTylUAMa3GUBGEe.woff2
https://fonts.gstatic.com/s/roboto/v51/KFO7CnqEu92Fr1ME7kSn66aGLdTylUAMa3iUBGEe.woff2
https://fonts.gstatic.com/s/roboto/v51/KFO7CnqEu92Fr1ME7kSn66aGLdTylUAMa3CUBGEe.woff2
https://fonts.gstatic.com/s/roboto/v51/KFO7CnqEu92Fr1ME7kSn66aGLdTylUAMa3-UBGEe.woff2
https://fonts.gstatic.com/s/roboto/v51/KFO7CnqEu92Fr1ME7kSn66aGLdTylUAMawCUBGEe.woff2
https://fonts.gstatic.com/s/roboto/v51/KFO7CnqEu92Fr1ME7kSn66aGLdTylUAMaxKUBGEe.woff2
https://fonts.gstatic.com/s/roboto/v51/KFO7CnqEu92Fr1ME7kSn66aGLdTylUAMa3OUBGEe.woff2
https://fonts.gstatic.com/s/roboto/v51/KFO7CnqEu92Fr1ME7kSn66aGLdTylUAMa3KUBGEe.woff2
https://fonts.gstatic.com/s/roboto/v51/KFO7CnqEu92Fr1ME7kSn66aGLdTylUAMa3yUBA.woff2
https://fonts.gstatic.com/s/materialsymbolsoutlined/v391/kJEhBvYX7BgnkSrUwT8OhrdQw4oELdPIeeII9v6oFsI.woff2
EOF
```

Generate the stylesheet from the same Google CSS, rewriting only the
`fonts.gstatic.com` base to `/fonts/` (keeps Google's exact subset
`unicode-range` values and weight declarations):

```sh
cd frontend
UA='Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36'
curl -fsS -A "$UA" 'https://fonts.googleapis.com/css2?family=Roboto:wght@300;400;500&display=swap' -o /tmp/roboto.css
curl -fsS -A "$UA" 'https://fonts.googleapis.com/css2?family=Material+Symbols+Outlined:opsz,wght,FILL,GRAD@20..48,100..700,0..1,-50..200&display=block' -o /tmp/material-symbols.css
sed 's#https://fonts.gstatic.com/s/roboto/v51/#/fonts/#g' /tmp/roboto.css > src/styles/_fonts.scss
sed 's#https://fonts.gstatic.com/s/materialsymbolsoutlined/v391/#/fonts/#g' /tmp/material-symbols.css >> src/styles/_fonts.scss
npx prettier --write src/styles/_fonts.scss
```

If the fetched CSS references different filenames (a newer `vNN` segment),
stop and report the drift; do not adopt unpinned files or hand-edit the
generated CSS.
