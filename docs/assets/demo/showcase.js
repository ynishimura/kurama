// Capture the cover and terminal from the local site, using its sample data.
// Serve site/ on port 8000 and run the following from an empty directory
// with a fresh playwright-cli session opened there. Copy kurama-* to docs/assets.
// playwright-cli run-code --filename=/path/to/docs/assets/demo/showcase.js
// ffmpeg -framerate 10 -i frame-%03d.png -vf "split[a][b];[a]palettegen=max_colors=96[p];[b][p]paletteuse=dither=none:diff_mode=rectangle" -loop 0 kurama-tour.gif
async page => {
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("http://127.0.0.1:8000/");
  await page.addStyleTag({ content: `
    .top, .actions, .tools, .caption { display: none }
    .landscape { bottom: 0 }
    .hero .wrap { padding: 0; height: 482px; display: grid; align-content: center; gap: 25px }
    .hero h1 { font-size: 142px }
    .hero p { margin: 0; font: 22px var(--mono); letter-spacing: .16em; color: var(--moon) }
    .demo { width: 1080px }
    .console { border-radius: 0 }
    .toolbar { height: 62px }
    .toolbar button { font-size: 18px; height: 62px }
    #screen { height: 274px; font-size: 20px; line-height: 1.68 }
  ` });
  await page.locator(".hero p").evaluate(p => { p.textContent = "AWS  /  APIs  /  SQL"; });
  await page.locator(".hero").screenshot({ path: "kurama-cover.png" });

  // Advance the paused terminal a few characters per frame. Hold each
  // result for three seconds so it can be read even in a small README.
  let frame = 0;
  const clip = await page.locator(".console").boundingBox();
  await page.screenshot({ clip, path: "kurama-still.png" });
  for (const button of await page.locator("[data-scene]").all()) {
    await button.click();
    const size = await page.locator("#command").evaluate(el => el.textContent.length);
    for (let end = 7; end < size + 128; end += 4) {
      await page.evaluate(n => { typed = n; renderScene(); }, Math.min(end, size + 1));
      await page.screenshot({ clip, path: "frame-" + String(frame++).padStart(3, "0") + ".png" });
    }
  }
}
