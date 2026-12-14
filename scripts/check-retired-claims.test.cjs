// Tests for check-retired-claims.cjs (AD-030 enforcement).
const { test } = require('node:test');
const assert = require('node:assert');
const { isRetiredClaim, isScanned, scanText } = require('./check-retired-claims.cjs');

test('flags the canonical retired tagline', () => {
  assert.ok(isRetiredClaim('4DA reads the internet — and gets sharper every day.'));
  assert.ok(isRetiredClaim('Privately, locally, sharper every day.'));
});

test('flags the retired beat', () => {
  assert.ok(isRetiredClaim('It learns from how you engage with what it shows you.'));
});

test('flags compound-intelligence commercial claims', () => {
  assert.ok(isRetiredClaim('Signal adds compound intelligence to 4DA.'));
  assert.ok(isRetiredClaim('Intelligence that compounds. $12/mo.'));
  assert.ok(isRetiredClaim('scored content that compounds over time'));
});

test('flags behavior-learning as a feature name', () => {
  assert.ok(isRetiredClaim('<li>Behavior learning</li>'));
  assert.ok(isRetiredClaim('Behavioural learning kicks in'));
});

test('flags the interaction-learning promise family (GPT audit finding 5)', () => {
  // The three live strings found on 2026-08-23 — each must now trip the gate.
  assert.ok(isRetiredClaim('If it\'s relevant, the ACE engine will learn from your interaction.'));
  assert.ok(isRetiredClaim('Save items like this to train the system to surface similar content.'));
  assert.ok(isRetiredClaim('No specific technologies detected. 4DA will learn from your activity.'));
  // Variants of the same promise.
  assert.ok(isRetiredClaim('4DA learns from your behavior over time'));
  assert.ok(isRetiredClaim('the system learns from you'));
  assert.ok(isRetiredClaim('rate items — teaching the system what matters'));
  assert.ok(isRetiredClaim('Record click/save/dismiss on a content item to sharpen future scoring.'));
  assert.ok(isRetiredClaim('This feedback helps 4DA learn user preferences over time.'));
  assert.ok(isRetiredClaim('Items are scored based on learned preferences from past interactions.'));
});

test('allows true statements about explicit, user-authored mechanisms', () => {
  assert.ok(!isRetiredClaim('Add the technology as an interest in Settings > Interests.'));
  assert.ok(!isRetiredClaim('Explicit topic suppression works through exclusions.'));
  assert.ok(!isRetiredClaim('save, dismiss, and rate items')); // Learned Preferences (real feature)
  assert.ok(!isRetiredClaim('training the model locally with Ollama')); // not "the system"
});

test('allows the surviving true claim (re-judging)', () => {
  assert.ok(!isRetiredClaim("yesterday's noise becomes tomorrow's signal"));
  assert.ok(!isRetiredClaim('when the engine improves it re-judges the corpus'));
});

test('allows code identifiers', () => {
  assert.ok(!isRetiredClaim('const score = computeCompoundAdvantage();'));
  assert.ok(!isRetiredClaim('mod compound_score;'));
  assert.ok(!isRetiredClaim('"compound_advantage" — Measures intelligence leverage'));
  assert.ok(!isRetiredClaim('node scripts/compound-quality-check.cjs'));
});

test('allows neutral uses of compound', () => {
  assert.ok(!isRetiredClaim('interest compounds annually in finance'));
  assert.ok(!isRetiredClaim('a compound sentence'));
});

test('flags the compound-knowledge family (public-surface sweep, 2026-12-15)', () => {
  // The live strings: site/src/framework.njk, docs/philosophy/THE-4DA-FRAMEWORK.md, the in-app
  // Framework page, and the Rust-on-Tauri post. Each had passed the gate for months.
  assert.ok(isRetiredClaim('a replicable methodology for building software that compounds knowledge privately.'));
  assert.ok(isRetiredClaim('<h2 id="compound">7. The Compound Knowledge Thesis</h2>'));
  assert.ok(isRetiredClaim('a private intelligence system compounds knowledge in ways that cloud systems cannot.'));
  assert.ok(isRetiredClaim('<h3>7.2 Why Local Systems Compound</h3>'));
  assert.ok(isRetiredClaim('The compound thesis extends to teams through encrypted metadata sharing:'));
  assert.ok(isRetiredClaim("<strong>Compound, don't aggregate.</strong> Individual depth beats collective breadth."));
  assert.ok(isRetiredClaim('<strong>Compound, don’t aggregate.</strong>'));
  assert.ok(isRetiredClaim('Build systems that deepen for one user, not systems that average across many.'));
  assert.ok(isRetiredClaim('privacy-first, structurally-governed, compound-knowledge systems.'));
  assert.ok(isRetiredClaim('<tr><td>Compound Knowledge</td><td>Intelligence that deepens for a specific user over time</td></tr>'));
  assert.ok(isRetiredClaim("{ id: 'compound', labelKey: 'Compound Knowledge' },"));
  assert.ok(isRetiredClaim('silently dropped user feedback writes, starving the learning pipeline that is the entire product.'));
  // Close variants of the same promise.
  assert.ok(isRetiredClaim('4DA is compounding your knowledge of the ecosystem.'));
  assert.ok(isRetiredClaim('Your knowledge compounds with every scan.'));
  assert.ok(isRetiredClaim('Knowledge that compounds, privately.'));
  assert.ok(isRetiredClaim('Intelligence that deepens the longer you use it.'));
  assert.ok(isRetiredClaim('An understanding of your stack that deepens with use.'));
  assert.ok(isRetiredClaim('The engine deepens for you over time.'));
  assert.ok(isRetiredClaim('The learning loop is the whole product.'));
  assert.ok(isRetiredClaim('the learning engine is the product'));
});

test('allows innocent text near the compound-knowledge family', () => {
  // Finance and course copy: "compound" about money, never about what 4DA knows.
  assert.ok(!isRetiredClaim('Reinvest early: compound interest does the rest.'));
  assert.ok(!isRetiredClaim('Three streams with compounding returns beat one large one.'));
  // "knowledge" without the promise.
  assert.ok(!isRetiredClaim('Search the knowledge base before opening a ticket.'));
  assert.ok(!isRetiredClaim('Knowledge Gaps lists dependencies you have not read about.'));
  assert.ok(!isRetiredClaim('compound queries against the knowledge base are not supported'));
  // Sentences the framework page keeps, about decisions and trust rather than a promise.
  assert.ok(!isRetiredClaim('<div class="fw-card-title">Consequences Compound</div>'));
  assert.ok(!isRetiredClaim('Dead code accumulates. Decision debt compounds.'));
  assert.ok(!isRetiredClaim('At scale, this asymmetry compounds into either trust or distrust.'));
  // The reworded sentences that replaced the retired ones.
  assert.ok(!isRetiredClaim('our worst single bug class was an argument-name mismatch that silently dropped user feedback writes.'));
  assert.ok(!isRetiredClaim('a replicable methodology for building private, locally run developer software.'));
  assert.ok(!isRetiredClaim('the section that argued a local system grows more valuable the longer it runs has been removed'));
  assert.ok(!isRetiredClaim('What the team learned stays written down instead of evaporating between sprints.'));
  // Nearby words that are not the family.
  assert.ok(!isRetiredClaim('the stale multiplier deepens for superseded releases'));
  assert.ok(!isRetiredClaim('fn stale_multiplier_deepens_for_superseded_releases() {'));
  assert.ok(!isRetiredClaim('A machine learning pipeline scores the embeddings.'));
  assert.ok(!isRetiredClaim('Learning Opportunities'));
});

test('STREETS course pages are outside the gate; the framework page and the app are inside it', () => {
  // The course uses "compound" about income streams in 13 languages; it is excluded by path, so
  // even a sentence the patterns would match there is never read.
  assert.ok(!isScanned('site/src/streets/stacking-streams.md'));
  assert.ok(!isScanned('site/src/streets/de/stacking-streams.md'));
  assert.ok(!isScanned('docs/streets/module-7.md'));
  assert.ok(!isScanned('streets-course/README.md'));
  // The surfaces this family lived on are read.
  assert.ok(isScanned('site/src/framework.njk'));
  assert.ok(isScanned('site/src/writing/rust-on-tauri-at-production-scale.njk'));
  assert.ok(isScanned('docs/philosophy/THE-4DA-FRAMEWORK.md'));
  assert.ok(isScanned('src/components/framework/FrameworkSections.tsx'));
  assert.ok(isScanned('README.md'));
  // The historical record and the gate's own tests are not.
  assert.ok(!isScanned('site/src/writing/retiring-a-claim-we-could-not-measure.njk'));
  assert.ok(!isScanned('scripts/check-retired-claims.test.cjs'));
});

test('scanText honours the retired-ok escape hatch', () => {
  const text = [
    '<!-- retired-ok: quoting the old tagline as history -->',
    'We used to say it "gets sharper every day" — we retired that claim.',
    'But this line saying it gets sharper every day is a violation.',
  ].join('\n');
  const hits = scanText(text);
  assert.strictEqual(hits.length, 1);
  assert.strictEqual(hits[0].line, 3);
});

test('scanText reports line numbers and snippets', () => {
  const hits = scanText('clean line\nSignal sells compound intelligence here\n');
  assert.strictEqual(hits.length, 1);
  assert.strictEqual(hits[0].line, 2);
  assert.match(hits[0].snippet, /compound intelligence/);
});
