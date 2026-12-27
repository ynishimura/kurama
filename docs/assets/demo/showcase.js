// Take the images of the README and the guide from the site, at twice their
// size: docs/assets/demo/images.sh serves the site and runs this.
async page => {
  const context = await page.context().browser().newContext({ deviceScaleFactor: 2, reducedMotion: "reduce", viewport: { width: 1280, height: 1000 } });
  page = await context.newPage();
  const open = async (language, style = "") => {
    await page.goto("http://127.0.0.1:8138/" + (language === "ja" ? "?lang=ja" : ""));
    await page.locator("#audit .screen .bold").first().waitFor();
    await page.evaluate(() => document.fonts.ready);
    await page.addStyleTag({ content: ".top { display: none !important }" + style });
  };
  const next = async player => page.locator(player + " .next").click();

  const cover = height => `
    .lead, .actions, .facts, .watch { display: none }
    .landscape { bottom: 0; background-position: 50% 45% }
    .landscape::after { background: linear-gradient(90deg, #070c16e6, #090f19a6 34%, transparent 58%) }
    .hero .wrap { height: ${height}px; padding: 0; display: grid; align-content: center }
    .seal { font-size: 24px; margin-bottom: 26px }
    h1 { max-width: 8em; font-size: 70px }
    :lang(ja) h1 { font-size: 64px }`;

  for (const language of ["en", "ja"]) {
    await open(language, cover(500));
    await page.locator("#hero").screenshot({ path: `cover.${language}.png` });
    await open(language, ".flow { margin: 0; padding: 28px; background: #090e16 }");
    await page.locator(".flow").screenshot({ path: `request.${language}.png` });

    // The tour shows a step and the key that leads to the next one.
    await open(language, ".tabs, .toggle, .previous { display: none !important } .console { border-radius: 0; box-shadow: none }");
    await page.locator("#tour").evaluate(player => { player.style.height = player.offsetHeight + "px"; });
    let frame = 0;
    for (const tour of ["agent", "api", "data"]) {
      await page.locator(`[data-tour=${tour}]`).dispatchEvent("click");
      const steps = await page.evaluate(id => fetch("screens.json").then(r => r.json()).then(all => all.tours.find(one => one.id === id).steps.length), tour);
      for (let step = 0; step < steps; step++) {
        if (step) await next("#tour");
        await page.locator("#tour").screenshot({ path: `tour.${language}.${String(frame++).padStart(2, "0")}.png` });
      }
    }
  }

  await page.goto("http://127.0.0.1:8138/assets/kurama-social.svg");
  await page.locator("svg").screenshot({ path: "social.png" });

  // The screens of the guide are the terminal alone.
  await open("en", ".tabs, .caption { display: none !important } .console { border-radius: 0; box-shadow: none; border: 0 }");
  for (const [name, tour, steps] of [["home", "aws", 1], ["db", "db", 1], ["first-run", "connect", 0], ["explorer", "api", 1], ["chart", "data", 2]]) {
    await page.locator(`[data-tour=${tour}]`).dispatchEvent("click");
    for (let step = 0; step < steps; step++) await page.locator("#tour .next").dispatchEvent("click");
    await page.locator("#tour").screenshot({ path: name + ".png" });
  }
  await page.locator("#audit").screenshot({ path: "audit.png" });
  await context.close();
}
