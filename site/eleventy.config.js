export default function(eleventyConfig) {
  // Pass through static assets from site root to output root
  eleventyConfig.addPassthroughCopy({ "hero-bg.mp4": "hero-bg.mp4" });
  eleventyConfig.addPassthroughCopy({ "hero-sun.jpg": "hero-sun.jpg" });
  // The live sun in the home page's hero: the WebGL renderer, and the picture that
  // shows until it runs (and stays when it cannot).
  eleventyConfig.addPassthroughCopy({ "sun.js": "sun.js" });
  eleventyConfig.addPassthroughCopy({ "sun-still.webp": "sun-still.webp" });
  // Inter and JetBrains Mono with their licences, declared in _includes/head.njk.
  // (scan/ carries its own copies: it is self-contained.)
  eleventyConfig.addPassthroughCopy({ "fonts": "fonts" });
  // The licence email's header mark (email-shell.js). Emails must reference it by
  // absolute URL — Gmail strips data: URIs — so it has to be a hosted asset.
  eleventyConfig.addPassthroughCopy({ "email-sun.jpg": "email-sun.jpg" });
  eleventyConfig.addPassthroughCopy({ "og-image.png": "og-image.png" });
  // robots.txt lives in src/ and .txt is not an Eleventy template format, so it
  // needs an explicit passthrough. (This previously pointed at a site-root
  // "robots.txt" that does not exist, so no robots.txt was emitted at all.)
  eleventyConfig.addPassthroughCopy({ "src/robots.txt": "robots.txt" });
  // security.txt (RFC 9116) names the contact SECURITY.md gives. Like robots.txt it
  // needs an explicit passthrough. Its Expires line must stay in the future and
  // under a year ahead: scripts/verify-site-build.cjs fails the build once it has
  // passed and warns in its last 30 days.
  eleventyConfig.addPassthroughCopy({ "src/.well-known/security.txt": ".well-known/security.txt" });
  eleventyConfig.addPassthroughCopy({ "screenshots": "screenshots" });
  // NOTE: nothing internal ships here. merch-photos/ are Shopify upload masters
  // (merch.njk renders product images from the Shopify Storefront API, not from
  // this repo), shopify-theme.css belongs in the Shopify admin, and
  // test-e2e-stripe.mjs is an internal harness. None of them are passed through.
  //
  // The API handlers are NOT copied to the static output either. They run as
  // Cloudflare Pages Functions from site/functions/, which Pages picks up
  // directly from the project root — copying source into _site would expose it
  // publicly AND collide with Functions routing.
  // _redirects + _headers must live in the OUTPUT dir to take effect on Pages.
  eleventyConfig.addPassthroughCopy({ "_redirects": "_redirects" });
  eleventyConfig.addPassthroughCopy({ "_headers": "_headers" });
  // Stack Scan — self-contained static app (no analytics by design; it stays out of
  // base.njk so nothing added there can reach it — the page's promise is a clean
  // Network tab)
  eleventyConfig.addPassthroughCopy({ "scan": "scan" });

  return {
    dir: {
      input: "src",
      output: "_site",
      includes: "_includes"
    }
  };
}
