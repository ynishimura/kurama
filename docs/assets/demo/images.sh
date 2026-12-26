#!/usr/bin/env bash
# Make the images of the README and the guide from the site and its recorded
# screens (record.py). Needs playwright-cli, cwebp, img2webp and ImageMagick.
set -euo pipefail

demo="$(cd "$(dirname "$0")" && pwd)"
assets="$(dirname "$demo")"
work="$(mktemp -d)"
python3 -I -m http.server 8138 --bind 127.0.0.1 --directory "$demo/../../../site" > /dev/null 2>&1 &
server=$!
trap 'kill "$server"; rm -r "$work"' EXIT

cd "$work"
playwright-cli -s=kurama-images open about:blank > /dev/null
playwright-cli -s=kurama-images run-code --filename="$demo/showcase.js"
playwright-cli -s=kurama-images close > /dev/null

for language in en ja; do
  suffix="$([[ $language == ja ]] && echo .ja || true)"
  cwebp -quiet -q 88 "cover.$language.png" -o "$assets/kurama-cover$suffix.webp"
  cwebp -quiet -q 90 "request.$language.png" -o "$assets/kurama-request$suffix.webp"
  img2webp -loop 0 -lossless -m 6 -d 4500 "tour.$language".*.png -o "$assets/kurama-tour$suffix.webp" > /dev/null
  cwebp -quiet -lossless -z 9 "tour.$language.00.png" -o "$assets/kurama-still$suffix.webp"
done
for screen in home db first-run explorer chart audit; do
  cwebp -quiet -lossless -z 9 "$screen.png" -o "$assets/kurama-$screen.webp"
done
magick social.png -resize 1280x640 -quality 90 "$assets/kurama-social.jpg"
