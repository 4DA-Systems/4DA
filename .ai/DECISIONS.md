# Architectural Decisions Log
## Engineering Memory for 4DA

> **Authority Level: STANDARD** — Decisions are subordinate to both `INVARIANTS.md` and `WISDOM.md`. A decision cannot override an invariant or contradict a principle. Decisions override mitigations in `FAILURE_MODES.md`. Authority stack: `INVARIANTS.md` > `WISDOM.md` > `DECISIONS.md` > `FAILURE_MODES.md` > `CLAUDE.md`.

**Version:** 2.0.0
**Source:** Restored to `.ai/DECISIONS.md` on 2026-06-27 from the archived log (`.claude/plans/archive-2026-04-18/ai/DECISIONS.md`, AD-001→AD-025), reconciled against current code/license state, with AD-026 promoted from code evidence. The file had been referenced by `CLAUDE.md`, the WISDOM authority stack, and the pre-push hook but did not exist on disk.
**Purpose:** Prevent re-litigation of settled decisions.

---

## How to Use This File

1. **Before proposing changes:** Check if a relevant decision already exists.
2. **When making new decisions:** Add to this file immediately with a sequential `AD-NNN` id.
3. **When challenging decisions:** Note alternatives in the "Considered" section; re-litigation requires new evidence.
4. **When a decision evolves:** Keep the original entry for the historical record and append a dated **Update** note (or mark `Status: Superseded by AD-YYY`). Do not silently rewrite history.

## Decision Statuses

| Status | Meaning |
|--------|---------|
| **Final / Accepted** | Active and in effect. This is how the project works. |
| **Active** | In effect but expected to transition (e.g., warnings-mode CI graduating to blocking). |
| **Superseded** | Replaced by a newer decision; the superseding `AD-YYY` is noted. |
| **Deprecated** | No longer applicable; the system has changed enough that the decision is irrelevant. |

---

## Core Architecture

### AD-001: Tauri 2.0 over Electron
- **Decision:** Use Tauri 2.0 (Rust + WebView) instead of Electron.
- **Rationale:** 10x smaller binary, 5x faster startup, native Rust performance for indexing.
- **Considered:**
  - Electron: Rejected — too heavy for an ambient background tool.
  - Flutter: Rejected — less mature desktop support, Dart learning curve.
- **Date:** Project inception
- **Status:** Final

### AD-002: SQLite + sqlite-vec for Vector Storage
- **Decision:** Use SQLite with the vector-search extension for embeddings — single embedded file, no external database.
- **Rationale:** No external database needed, single file, portable, sufficient for a local-first app.
- **Considered:**
  - Pinecone/Weaviate: Rejected — violates local-first principle, adds complexity.
  - PostgreSQL + pgvector: Rejected — too heavy for a desktop app.
  - Qdrant: Rejected — external dependency for a local-first app.
- **Date:** Project inception
- **Status:** Final
- **Update (2026-06-27):** The original decision named `sqlite-vss`. The codebase now uses `sqlite-vec` (`src-tauri/Cargo.toml`: `sqlite-vec = "0.1"`), the maintained successor extension and SQLCipher-compatible. KNN queries require `k = ?` in the `WHERE` clause, not a trailing `LIMIT` (see `CLAUDE.md` gotchas). The decision (SQLite-embedded vector search, local-first) is unchanged; the extension implementation moved vss→vec.

### AD-003: BYOK (Bring Your Own Key) Model
- **Decision:** Users provide their own API keys, never stored remotely.
- **Rationale:** Privacy-first principle, no server costs, user controls their data.
- **Considered:**
  - Server-side API proxy: Rejected — privacy violation, liability.
  - Free tier with our keys: Rejected — unsustainable, creates wrong incentives.
- **Date:** Project inception
- **Status:** Final

---

## Embedding Strategy

### AD-004: Embedding Model Selection
- **Decision:** Use fastembed with MiniLM-L6-v2 (384 dimensions) for local embeddings, in-process by default.
- **Rationale:** Runs locally without API calls, deterministic results, sufficient quality for similarity search, fast CPU inference.
- **Considered:**
  - OpenAI text-embedding-3-small: Good but requires an API and costs money.
  - Ollama embeddings: Viable fallback but slower.
- **Date:** Phase 0 implementation
- **Status:** Final — fastembed (ONNX) is the in-process default; Ollama is the fallback; zero vectors are the last resort.

---

## Frontend Architecture

### AD-005: React 19 + TypeScript + Tailwind v4
- **Decision:** Standard modern web stack (React 19, Tailwind v4, Vite).
- **Rationale:** Developer familiarity, excellent tooling, Tailwind for rapid UI.
- **Considered:**
  - Vue: Rejected — smaller ecosystem.
  - Svelte: Rejected — less mature Tauri integration.
  - Solid: Rejected — smaller community.
- **Date:** Project inception
- **Status:** Final

---

## Design System

### AD-006: Matte Black Minimalism
- **Decision:** Dark theme (#0A0A0A base), minimal chrome, gold accent used sparingly.
- **Rationale:** An ambient tool should be visually quiet, not attention-seeking.
- **Considered:**
  - Light theme: Rejected as the *default* — most developers prefer dark. (A "Paper" light theme has since shipped as an opt-in, not a replacement of the matte-black default.)
  - Colorful UI: Rejected — too attention-seeking for an ambient tool.
- **Date:** Project inception
- **Status:** Final

---

## CADE Decisions

### AD-007: Cognition Artifacts in .ai/
- **Decision:** Create a dedicated `.ai/` directory for cognition artifacts, separate from `.claude/` (runtime state and hooks).
- **Rationale:** `.ai/` holds stable truth-source documents that define agent behavior; `.claude/` holds dynamic runtime state. Clear separation of concerns.
- **Considered:**
  - Merge with `.claude/`: Rejected — conflates runtime and truth-source.
  - Root-level files: Rejected — clutters the project root.
- **Date:** CADE implementation
- **Status:** Final

### AD-008: Two-Phase Protocol Enforcement
- **Decision:** Require an explicit Phase 1 (Orientation) before Phase 2 (Execution).
- **Rationale:** Prevents premature coding, ensures shared understanding before work begins, reduces rework from misunderstood requirements.
- **Date:** CADE implementation
- **Status:** Final

### AD-009: CI as Validation Authority
- **Decision:** GitHub Actions CI is the validation authority, not the agent.
- **Rationale:** Agents cannot self-certify correctness; machine verification prevents fabricated claims; CI logs are the audit trail.
- **Considered:**
  - Agent self-validation: Rejected — agents can fabricate confidence.
  - Manual review only: Rejected — not scalable.
- **Date:** CADE implementation
- **Status:** Final

### AD-010: Warnings-First CI Rollout
- **Decision:** Start CI gates in warnings mode (`continue-on-error: true`), then graduate to blocking.
- **Rationale:** Allows baseline establishment, prevents productivity loss during tuning, graduates to blocking once patterns are understood.
- **Date:** CADE implementation
- **Status:** Active — most gates have since graduated to blocking (aggregate gates + branch protection); retained as the historical rollout decision.

### AD-011: Frontend Test Infrastructure First
- **Decision:** Set up Vitest infrastructure without writing extensive tests initially.
- **Rationale:** Gets gates in place, allows incremental test addition, doesn't derail the main CADE implementation.
- **Date:** CADE implementation
- **Status:** Final

---

## Void Engine

### AD-012: Void Engine — Heartbeat is Production, Universe is Experimental
- **Decision:** The Void Engine heartbeat (ambient 48px signal indicator) is a production feature. The 3D universe (Three.js spatial visualization) is experimental and receives no further investment until the core product loop (signals, briefings, feedback) is mature.
- **Rationale:**
  - The heartbeat communicates real system state (scanning, idle, stale, error, discoveries) through a 48px ambient glow, fitting the "quiet ambient tool" philosophy.
  - The 3D universe contradicts 4DA's core value proposition — 4DA *delivers* what matters; it doesn't ask you to explore a cloud of dots (delivery mode, not discovery mode).
  - Johnson-Lindenstrauss random projection (384-dim → 3D) doesn't produce human-interpretable clusters.
  - The Three.js bundle (~908KB) is ~2.5x the rest of the app for a rarely-used feature (code-split via `React.lazy`, so it costs nothing when not loaded).
  - Particle relevance scores were never populated (all 0.0).
- **Considered:**
  - Remove the universe entirely: Rejected — code is clean, code-split, and costs nothing unused; keeping it preserves optionality.
  - Invest in fixing the universe: Deferred — signals/briefings/feedback have higher ROI.
  - Make the universe primary: Rejected — antithetical to ambient delivery.
- **Date:** 2026-02-09
- **Status:** Final

### AD-013: Void Engine Signal Architecture
- **Decision:** Void signals are change-driven (emit only when values differ), not timer-driven; the frontend interpolates locally at 30fps.
- **Rationale:** Zero CPU cost when idle (most of the time for an ambient tool); emissions are hooked into real backend events (fetch start, analysis complete, error, ACE scan); the RAF loop with a cancelled flag prevents memory leaks on unmount.
- **Date:** 2026-02-09
- **Status:** Final

---

## Module Structure

### AD-014: lib.rs Decomposition into Focused Modules
- **Decision:** Split the monolithic `lib.rs` (3,835 lines) into focused modules while preserving all `use crate::` import paths via re-exports.
- **Rationale:** The single file had unrelated responsibilities (types, global state, embeddings, text processing, events, and 15+ Tauri commands). The re-export pattern means no other module needs to change. Same pattern that succeeded with the `scoring.rs` → `scoring/` split.
- **Structure:** `lib.rs` (mod declarations, re-exports, `run()`), `commands.rs`, `utils.rs`, `state.rs`, `embeddings.rs`, `types.rs`, `events.rs`.
- **Considered:**
  - Keep as a single file: Rejected — painful navigation, review, and merge conflicts.
  - Domain-specific `*_commands.rs` files: Deferred — would fragment the invoke_handler further.
- **Date:** 2026-02-15
- **Status:** Final

### AD-015: Re-export Pattern for Module Decomposition
- **Decision:** When splitting modules, always re-export from `lib.rs` to preserve `use crate::item` paths; never require callers to change imports.
- **Rationale:** Zero-disruption refactoring, incremental extraction (one module at a time, test after each), easy rollback.
- **Date:** 2026-02-15
- **Status:** Final

---

## License & Monetization

### AD-016: FSL-1.1-Apache-2.0 over BUSL-1.1
- **Decision:** Use FSL-1.1-Apache-2.0 for the application (switched from an earlier BUSL-1.1 plan).
- **Rationale:**
  - BUSL-1.1 is not OSI-approved, causing enterprise legal friction and developer hesitancy.
  - FSL-1.1 provides equivalent competitive-fork protection while converting to a permissive license.
  - FSL avoids the "HashiCorp backlash" association BUSL carries.
  - Apache 2.0 as the future/change license is permissive and widely trusted.
- **Considered:**
  - AGPL-3.0: Rejected — too restrictive for a desktop app, scares enterprise users.
  - MIT/Apache-2.0 immediately: Rejected — no competitive protection for monetization.
  - Keep BUSL-1.1: Rejected — adoption friction outweighs stricter protection.
- **Date:** 2026-02-17
- **Status:** Final
- **Update (2026-06-27):** Two details corrected against the live `LICENSE` and published packages:
  - **Conversion period is 3 years, not 2.** `LICENSE` sets `Change Date: 2029-04-20` ("the third anniversary"), converting to Apache License 2.0.
  - **The published MCP server is Apache-2.0, not MIT.** `@4da/mcp-server` (`package.json` of github.com/4DA-Systems/4da-mcp-server, its own repository since 2026-10-04) ships `"license": "Apache-2.0"`. The split is deliberate: the app is FSL-1.1-Apache-2.0; the published npm MCP server is Apache-2.0 for maximum ecosystem adoption. Do not "fix" this to MIT.

### AD-017: Signal Tier Feature Gate ($12/mo, $99/yr)
- **Decision:** Gate the Signal analysis layer behind a paid tier. The free tier retains all source adapters, the scoring engine, the feed UI, and basic signal detection.
- **Rationale:** The free tier must remain genuinely useful (sources + scoring + feed + BYOK-run AI) to drive adoption; Signal sells the analysis layer — the derived intelligence (Signal Chains, Knowledge Gaps, Semantic Shifts, temporal and identity analysis, persistent watchers) that the free engine does not compute. License key stored locally (BYOK philosophy extends to licensing).
- **Considered:**
  - Usage-based pricing: Rejected — unpredictable costs scare BYOK users.
  - Open core with a separate repo: Rejected — maintenance overhead of two codebases.
  - Donations/sponsorship only: Rejected — insufficient for sustainable development.
- **Date:** 2026-02-17
- **Status:** Final — see AD-025 for the BYOK-aware recalibration of exactly what is gated.

---

## Wisdom Layer

### AD-018: Wisdom Layer as Principles Document, Not Code Framework
- **Decision:** Implement the wisdom layer as `.ai/WISDOM.md` — a living document of principles, zero zones, and practical gates. Not a TypeScript framework, database schema, or enforcement engine.
- **Rationale:** Principles that live in a document get read; code that enforces principles gets worked around. 4DA's reality is one human + one AI partner. The MCP memory server already provides consequence tracking. Zero zones map directly to existing INVARIANTS.
- **Considered:**
  - Full TypeScript wisdom framework: Rejected — enterprise-grade governance creates friction without proportional benefit for solo development.
  - Database-backed consequence ledger with SQL triggers: Rejected — MCP memory already provides this.
  - No wisdom layer: Rejected — AI-assisted development at velocity requires explicit principles to prevent drift.
- **Date:** 2026-02-22
- **Status:** Final

### AD-019: AI Engineering Contract Absorbed into Wisdom Layer
- **Decision:** Merge the behavioral rules from `AI_ENGINEERING_CONTRACT.md` into `WISDOM.md` v2.0.0. The contract is superseded; WISDOM.md is the single behavioral authority.
- **Rationale:** Two behavioral documents with overlapping scope created authority ambiguity. The Wisdom Layer has autonomous enforcement hooks (PreToolUse gate, UserPromptSubmit processing, Stop capture); the contract had none. Contract concepts are fully absorbed (Two-Phase Protocol → Development Covenant, Forbidden Actions → Zero Zones, Validation Artifacts → Gate 3). The authority stack (INVARIANTS > WISDOM > DECISIONS > FAILURE_MODES > CLAUDE.md) eliminates precedence ambiguity.
- **Considered:**
  - Keep both documents: Rejected — overlapping authority with no precedence rule.
  - Delete the contract entirely: Rejected — it remains a historical reference (marked SUPERSEDED in place).
  - Create a constitution above both: Rejected — governance meta-layers add complexity without proportional benefit.
- **Date:** 2026-02-23
- **Status:** Final

### AD-020: Pure Rust Dependencies Over C/System Library Bindings
- **Decision:** When choosing between a Rust crate with C/system-library bindings and a pure-Rust alternative, prefer pure Rust when quality is comparable. Document exceptions explicitly with build instructions.
- **Rationale:** C-binding dependencies (tesseract, whisper-rs, system OpenSSL) cause Windows build failures, require vcpkg/system-lib setup, and add cross-platform fragility. Three independent experiences confirmed this (tesseract→ocrs, tesseract+whisper removal, native-binding failures). Pure-Rust crates (ocrs, pdf-extract, lopdf, docx-rs, calamine) eliminated whole categories of build problems. First pattern promoted via `/crystallize`.
- **Considered:**
  - Allow C bindings freely: Rejected — build failures and platform fragility outweigh marginal quality.
  - Ban C bindings absolutely: Rejected — sometimes no pure-Rust alternative exists (e.g., SQLite itself); exceptions are documented, not banned.
- **Date:** 2026-02-23 (crystallized from MCP memory)
- **Status:** Final

---

## Game Engine

### AD-021: Game Engine Achievement Schema (Pinned)
- **Decision:** Lock the achievement/game-state schema. Fields are final and must not be renamed or restructured without a new AD entry.
- **Schema:**
  - `Achievement`: `id`, `name`, `description`, `icon`, `counter_type`, `threshold`
  - `AchievementState` (frontend): the above + `current`, `unlocked`, `unlocked_at`
  - `AchievementUnlocked` (event): `id`, `name`, `description`, `icon`, `unlocked_at`
  - `GameState`: `counters: Vec<CounterState>`, `achievements: Vec<AchievementState>`, `streak`, `last_active`
  - `CounterState`: `counter_type`, `value`
- **Rationale:** The schema just underwent a breaking rename (`title`→`name`, `progress`→`current`, flat stats→`counters` array) requiring coordinated changes across six files; further churn multiplies cost for no user value. The counter-based design is clean and extensible — new achievements only add entries to `all_achievements()`.
- **Considered:**
  - Allow organic evolution: Rejected — the rename just cost a full-stack change; locking prevents repeats.
  - Add more fields now (rarity, category, xp_reward): Deferred — add when achievement count exceeds 25.
- **Date:** 2026-03-02
- **Status:** Final

---

## Tiers, Team & Monetization (continued)

### AD-022: Tier Rename Pro→Signal + Enterprise Tier + STREETS Coaching Deprecation
- **Decision:** Rename the "Pro" tier to "Signal", add an "enterprise" tier, and remove the STREETS Community/Cohort tiers.
- **Rationale:** "Signal" reinforces brand vocabulary ("All signal. No feed."), is identity-based not feature-based, and is unique in the market. The STREETS coaching/cohort tiers were never launched — the STREETS playbook stays free for all users (and now publishes on 4da.ai). Enterprise supports bottom-up PLG.
- **Tier structure:** Free → Signal ($12/mo, $99/yr) → Team ($29/seat/mo) → Enterprise (custom).
- **Backwards compat:** Legacy `"pro"` in settings.json is accepted via `is_paid_tier()`; new activations write `"signal"`. (User-facing language is always "Signal"; `ProGate`/`isPro` internal code is fine.)
- **Removed:** `STREETS_COMMUNITY_FEATURES`, `STREETS_COHORT_FEATURES`, `is_streets_feature_available()`, `require_streets_feature()`, `get_streets_tier()`, `activate_streets_license`.
- **Amended by:** AD-058 (2027-01-02): the STREETS playbook is deleted.
- **Date:** 2026-03-10
- **Status:** Final

### AD-023: Team Relay Architecture — Encrypted Metadata Sync
- **Decision:** Build a thin coordination relay server for Team/Enterprise multi-seat features. "Dumb relay, smart clients" — the relay stores and routes E2E-encrypted blobs and cannot read team metadata; clients aggregate locally.
- **Rationale:** 4DA is a desktop app — each seat has its own SQLite database; multi-seat features (shared DNA, signal-chain aggregation, team decisions, org dashboards) need a data transport layer. Four options were evaluated — (A) thin cloud relay, (B) designated coordinator machine, (C) Keygen metadata piggyback, (D) P2P mesh — and (A) won on reliability, UX, and privacy preservation.
- **Architecture:** `docs/strategy/TEAM-RELAY-ARCHITECTURE.md`.
- **Encryption:** XChaCha20Poly1305 + X25519 key exchange + HKDF derivation (all pure Rust).
- **Conflict resolution:** Last-Write-Wins with a Hybrid Logical Clock (not CRDTs — overkill for key-value metadata).
- **Transport:** WebSocket (real-time) + HTTP polling (offline catch-up).
- **Self-hosted:** Enterprise customers run the relay on their own infrastructure via Docker.
- **Crates:** chacha20poly1305 0.10, x25519-dalek 2, hkdf 0.12, uhlc 0.7, tokio-tungstenite 0.23; relay: axum, sqlx.
- **Date:** 2026-03-11
- **Status:** Final

### AD-024: Team/Enterprise Launch Deferral
- **Decision:** Ship Free + Signal tiers only at launch. Team and Enterprise are built and tested pre-launch but hidden from the pricing page until organic demand warrants activation.
- **Rationale:** Shipping identical functionality at three price points erodes trust. Team requires the relay + shared-intelligence features; Enterprise requires audit logs, webhooks, SSO, multi-team orgs — all built on the relay (AD-023). Building before launch ensures readiness; deferring visibility ensures quality.
- **Trigger to enable:** Organic user signals ("I wish my team could see this"), waitlist volume, or direct enterprise inquiry.
- **Date:** 2026-03-11
- **Status:** Final

### AD-025: BYOK-Aware Tier Recalibration
- **Decision:** Recalibrate Free vs Signal around BYOK reality. Free gets the engine *including* AI features that run on the user's own key (daily AI briefing, basic NL search, Learned Preferences — user-controlled filtering) at zero marginal cost. Signal sells the analysis layer (temporal analysis, identity intelligence, persistent watchers, "what you would have missed" analytics, Key Signals categorization, signal-classification labels).
- **Rationale:** The previous split gated AI features that cost 4DA nothing to provide (BYOK), which felt extractive and misaligned with privacy-first values. The new split gates the derived analysis layer — work the free engine does not perform — rather than a forward-looking claim about accumulated learning.
- **Considered:**
  - Keep AI features gated: Rejected — BYOK means zero marginal cost; gating pass-through compute feels extractive.
  - Make everything free: Rejected — the analysis layer is real proprietary value worth paying for.
  - Usage-based pricing for AI: Rejected — unpredictable costs scare BYOK users.
- **Date:** 2026-04-05
- **Status:** Final
- **Amended:** 2026-08-12 (AD-030) — "compound intelligence"/"behavior learning" framing replaced; the free/paid boundary itself is unchanged.
- **Code:** `src-tauri/src/settings/license/gating.rs` — `natural_language_query` and `generate_ai_briefing` run on the user's key and are intentionally *not* in `SIGNAL_FEATURES`.

### AD-026: Developer DNA Un-gated — Free-Tier Viral Sharing
- **Decision:** Leave Developer DNA cards un-gated and free (deliberately excluded from the `SIGNAL_FEATURES` list).
- **Rationale:** Developer DNA is a viral growth loop — shareable DNA cards drive word-of-mouth and team adoption. Paywalling a core identity/sharing feature would suppress the network effect that brings new users in. The paid surface is the Signal-tier analysis that DNA feeds into (AD-025), not the shareable card itself. *(Amended 2026-08-12, AD-030.)*
- **Considered:**
  - Gate DNA behind Signal: Rejected — kills the free viral sharing loop that drives acquisition.
  - Gate only DNA *export/sharing*: Rejected — friction on the exact action that creates the growth loop.
- **Date:** 2026-05-25
- **Status:** Final
- **Code:** `src-tauri/src/settings/license/gating.rs:38` — "Developer DNA un-gated (AD-026): free tier viral sharing of DNA cards".

### AD-027: Cloud Embedding Requires Explicit Opt-In — Local-Only by Default (INV-004)
- **Decision:** Embedding never leaves the machine unless the user explicitly opts in via `llm.allow_cloud_embeddings` (default `false`). `embed_texts` routes through a single pure decision point, `resolve_embedding_route`, which can only return a cloud route when the opt-in is set. Setting a cloud *LLM* key no longer, as a side-effect, sends embeddings — including local file / project / context content — to `api.openai.com`.
- **Rationale:** `embed_texts` was content-agnostic: with `provider=openai` (or `anthropic` + an OpenAI key) it embedded ALL callers' text via OpenAI, and its callers include the ACE project scanner, README indexing, and context ingestion — i.e. the user's local files. A user who picked a cloud provider for *chat* silently shipped their indexed local content to OpenAI (retained 30 days per OpenAI policy). That is a direct violation of Principle #1 / INV-004 ("raw data never leaves the machine without explicit consent"). Default-off is the only posture consistent with a privacy-first, local-first product. `fastembed-local` is a default feature, so gated-off users embed locally (ONNX, zero network) with no loss of capability.
- **Considered:**
  - Keep content-agnostic routing, document the behaviour: Rejected — a documented silent exfiltration is still a silent exfiltration; violates the founding promise.
  - Tag each call site as local vs shareable and only gate "local" content: Rejected — brittle, easy to regress, and the honest default for a local-first app is that *nothing* leaves without consent.
  - Remove cloud embeddings entirely: Rejected — some users legitimately want OpenAI embeddings; the fix is consent, not removal.
- **Migration:** A one-shot `app_meta`-guarded reconciliation (`embedding_privacy_gate_v1`) re-embeds exactly the previously-cloud cohort into the local vector space on first launch after upgrade; existing local users store a byte-identical identity and are untouched. The persisted embedding identity now carries a `(cloud)` marker only on the cloud route, so a later opt-in/opt-out re-embeds honestly.
- **Date:** 2026-07-07
- **Status:** Final
- **Code:** `src-tauri/src/embeddings.rs` (`resolve_embedding_route`, `EmbeddingRoute`); `src-tauri/src/settings/types.rs` (`LLMProvider::allow_cloud_embeddings`); `src-tauri/src/reembed.rs` (`effective_embedding_identity`, `check_embedding_privacy_gate_migration`); `src-tauri/src/app_setup.rs` (startup wiring). Opt-in is config-only for now (`data/settings.json`); a settings-UI toggle is a deliberate follow-up.

### AD-028: Signal Lifetime Plan — Included, Priced at 3× Annual ($299 AUD)
- **Decision:** Sell a Signal Lifetime license: $299 AUD one-time (3.0× annual), alongside monthly ($12) and annual ($99). Lifetime = all Signal features and all future Signal updates for the lifetime of the 4DA product; the signed key verifies offline (2099 expiry), so the license keeps working even if 4DA is discontinued. Defined in TOS §4.1; 14-day money-back in TOS §5.3.
- **Rationale:** 4DA has zero marginal cost per Signal user (BYOK + local-first + stateless Cloudflare licensing), so lifetime carries none of the hosted-SaaS liability. The lifetime promise is unusually honest here because the cost structure carries it, not a forward-looking product claim: zero marginal cost per Signal user, and a signed key that verifies offline to 2099 — so the license keeps working even if 4DA is discontinued. The buyer psychographic (privacy-first, local-first developers) is the most subscription-averse segment in software; a buy-once option answers the "why does local software need rent?" objection that otherwise dominates launch threads. Priced at 3.0× annual (low end of the credible 3–5× band) rather than the un-decided $249 (2.5×) that had sat on the page since 2026-03-23, which over-cannibalized annual.
- **Considered:**
  - No lifetime (subscription only): Rejected — brand-dissonant for local-first; loses the anti-subscription buyer entirely.
  - Keep $249 (2.5× annual): Rejected — below the credible ratio band; converts the highest-LTV cohort at a discount.
  - Perpetual-license-plus-3-years-updates (Sublime/JetBrains model): Rejected — requires version-gated licensing that isn't built; current implementation (2099 expiry) already delivers honest full lifetime.
  - Capped "founder seats": Deferred — can be applied operationally at any time by deactivating the Stripe price; no code needed.
- **Context:** The lifetime toggle shipped 2026-03-23 inside an unrelated bulk commit with no decision record, and the Stripe price was never provisioned — the buy button 500'd until found by live E2E verification on 2026-07-26. This AD retroactively makes the call explicit.
- **Date:** 2026-07-26
- **Status:** Final
- **Amended:** 2026-08-12 (AD-030) — compounding rationale replaced; the $299 price and lifetime terms are unchanged.
- **Code:** `site/src/signal.njk` (plan toggle), `site/functions/api/signal/checkout.js` (payment mode), `site/functions/api/license/refresh.js` (lifetime entitlement), `site/functions/api/license/activate.js` (2099 expiry; at `api/streets/activate` until 2026-08-20), `site/setup-signal.mjs` (price provisioning), TOS §4.1/§4.2/§5.3.

### AD-029: Behavioral Learning Demoted from Scoring Authority
- **Decision:** Engagement-derived signals no longer move relevance scores or verdicts. Removed from scoring (PIPELINE_VERSION 19): the engagement multiplier's user-history terms (affinity ×0.3–1.7, anti-topics, feedback boosts, taste embedding, learned source quality), the confirmation gate's learned axis, the topic-attention-gap boost (deleted outright), persona-posterior and stability-facet score injections, ACE anti-topic auto-exclusions, autophagy scoring corrections (calibration deltas, topic half-lives, source/feed autopsies, anti-patterns, archetypes), synthetic affinity seeding, both threshold auto-tuners (frozen at the 0.40 default; kv resurrection path removed), and the MCP fallback scorer's affinity/anti weights. KEPT: all context learning (ACE stack/dep/git grounding), item-side community signal, verdict epochs, capture pipeline + Learned Preferences panel (pin/forget/reset), engagement dashboards, Brief-rejection demotions, and user-authored exclusions.
- **Rationale:** Accuracy first (Principle 5). Four documented incidents in two months: the 2026-07-13 doom loop (passive scroll noise drove the user's own stack to −1.0 affinity at ×[0.3,1.7] authority — "yesterday's noise becomes tomorrow's signal" running in reverse); the v18 attention-boost cap bypass (145 look-alike crates over threshold); the silently dead capture wiring (2026-06-07); and the 2026-08-11 degenerate calibration curve (fit from mislabeled pairings, survived a DB reset as a file, remapped honest 1/5 judgments to 5/5 and inflated 48 items/cycle by +0.15 while re-recording its own output as training data). The capture layer ran three incompatible strength scales (one recorded dismissals as +0.3 positive). The loop was permanently starved (7 explicit feedback at 200k-corpus scale) so its benefit was never measurable — all risk, no demonstrated lift.
- **Considered:**
  - Full removal (delete capture + learning): Rejected — destroys the honest, user-controllable surfaces (preferences panel, dashboards), orphans the product promise where it is load-bearing (AD-028 lifetime rationale, AD-025/017 tier moat), and is not needed for accuracy once authority is removed.
  - Fix-in-place (keep weighting, patch bugs): Rejected — the incident class re-offends (four in two months), the data remains starved, and an unmeasurable benefit cannot justify a repeatedly-measured cost.
- **Re-enable criteria (ALL required):** (1) one unified capture strength scale across ACE/ContextEngine/MCP with no positive-valued negative gestures; (2) a calibration-harness (/calibrate) measured lift over the neutral baseline on labeled data; (3) degeneracy guards on every fitted artifact at save AND load, with raw (pre-transform) values persisted; (4) fitted state bound to the corpus it was fit on (no artifact outliving its data); (5) a user-visible off switch.
- **Date:** 2026-08-11
- **Status:** Final
- **Amended:** 2026-08-17 (AD-031 / v20b) — the "Full removal" option this AD rejected was PARTIALLY adopted: the IMPLICIT half of the capture layer (scroll/ignore signals, the topic_affinities / anti_topics / source_preferences / activity_patterns tables, persona-posterior updates, the three affinity anomaly detectors) is now deleted, because the honest user-facing surfaces the rejection protected (Learned Preferences panel, its readers) were themselves removed in v20a — the "destroys honest surfaces" objection no longer applied. EXPLICIT capture (click/save/share/dismiss/mark_irrelevant/briefing/engagement_complete/save_with_context interactions, stability facets, record_item_feedback) and all context learning remain. Scoring is untouched (no PIPELINE_VERSION change); the re-enable criteria stand — a future re-enable now also requires rebuilding capture per criterion (1).
- **Code:** `scoring/pipeline_v2.rs`, `scoring/gate.rs`, `scoring/context.rs`, `scoring/semantic/boost.rs`, `scoring/triage.rs`, `scoring/affinity.rs` (now display-only), `monitoring.rs` + `ace/mod.rs` + `commands.rs` + `ace_commands/scanning.rs` (tuner freeze), `analysis_status.rs` (seed removal), `calibration.rs`/`calibration_store.rs`/`analysis_rerank.rs` (mesh guards), `db/migrations.rs` Phase 103, `mcp-4da-server/src/db.ts`. Amends INV-023.

### AD-030: Retire the "Gets Sharper Every Day" Product Promise
- **Decision:** Retire "gets sharper every day" as the canonical one-sentence description, and remove derivative compounding / behavioural-learning promises from all user-facing surfaces. New canonical: **"4DA reads the internet for developers — privately, locally. Your codebase decides what's relevant."** KEPT: "All signal. No feed." (brand line); "Yesterday's noise becomes tomorrow's signal" **re-attributed** to corpus re-judging (verdict epochs + `scoring/reexamination.rs`), never to user engagement; factual description of Learned Preferences as a user-controlled filter; ACE stack/dependency context learning; the 92%/98% benchmark with its methodology intact as body copy (never headline); "compound knowledge" in THE-4DA-FRAMEWORK's authority-stack sense (developer process, not scoring accuracy).
- **Rationale:** Accuracy first (Principle 5). AD-029 removed the mechanism the promise described, and INV-023 now fixes the Learned Behavior weight at 0.0, stating learned behavior "feeds ONLY user-facing surfaces — never scores or verdicts." Roughly 30 in-app strings, the installer metadata, the homepage JSON-LD and a published npm README still assert the removed mechanism — several inside Score Autopsy, the explainability surface, which makes them live INV-023 violations rather than marketing taste. The claim was unsupportable even before v19: AD-029 records the loop as "permanently starved… all risk, no demonstrated lift." Partial softening (PR #414) left ~100 instances standing and produced live self-contradiction: `README.md` says the Learned axis is "Reserved — held out of scoring" while `site/src/docs/scoring.md` on the same domain said it "boosts or suppresses future scores." Pre-launch (public but unadvertised) is the only cheap moment to fix this; after launch it is a retraction.
- **Considered:**
  - Keep the tagline and rely on the v19 softening: Rejected — softened and un-softened copy sat on the same domain contradicting each other; "every day" remains false on cadence (improvement is per engine-update) and agency (it implies the user's usage drives it).
  - Keep it as aspirational marketing: Rejected — an unmeasurable headline claim baked into installer metadata and search-indexed structured data is exposure, not aspiration.
  - Delete the whole arc including "yesterday's noise becomes tomorrow's signal": Rejected — that line is true and implemented (re-examination + verdict epochs); deleting true differentiators to atone for false ones is over-correction.
  - "…and rejects 92% of it" as the new tagline: Rejected — a simulation-derived figure in the headline slot immediately after retiring a claim for being unmeasurable repeats the original error. 92%/98% stays in body copy with methodology.
  - Rename the `compound_advantage` metric and MCP tool: Rejected — it measures realized outcomes (window response rate, lead time, knowledge-gap closure), not accumulated learning, and it is a published MCP tool name. UI labels change; the API name does not.
- **House rewrite rule:** replace forward-looking promises with present-tense verifiable statements; re-attribute improvement from "your engagement" to "engine updates and your codebase."
- **Re-claim criteria:** An "improves with use" claim may be made only after the AD-029 re-enable criteria are met AND a `/calibrate`-measured lift over the neutral baseline is published. At that point the claim would be made for the first time with evidence behind it.
- **Enforcement:** `scripts/check-retired-claims.cjs` (wired into `test:scripts` + `validate`) fails the build on retired phrases outside allowlisted historical-record files.
- **Date:** 2026-08-12
- **Status:** Final — amends AD-017, AD-025, AD-026, AD-028.

### AD-031: Remove the Implicit Behavioral-Capture Layer (v20b)
- **Decision:** Delete implicit behavioral capture end-to-end: the scroll/ignore signal emitters (`use-view-tracking.ts`, the `Scroll`/`Ignore` BehaviorAction variants, `on_implicit_skip`), the derived-profile writers (topic_affinities, anti_topics, source_preferences, activity_patterns, persona-posterior updates), their remaining readers of the now-dropped tables (the three affinity anomaly detectors, the tech-radar affinity overlay, the learned_behavior export section; standing-query suggestions and Developer DNA engaged-topics re-sourced to explicit engagement instead), and the backing tables (migration Phase 105 drops topic_affinities, anti_topics, activity_patterns, source_preferences, persona_posterior, posterior_snapshots). Also removed in the same change, as a separate proof class (write-only, not implicit): the `decision_outcome` digest analyzer, whose output no reader ever consumed. KEPT: explicit engagement capture (`interactions` rows for click/save/share/dismiss/mark_irrelevant/briefing_click/briefing_dismiss/engagement_complete/save_with_context), stability_detector facets, `record_item_feedback`, skill-gap detection over the explicit six-type predicate, the engagement dashboard, and data export of feedback/interactions. `interactions` rows are NOT deleted — the bootstrap-mode count (`scoring/context.rs`) reads them, and deleting rows would flip bootstrap state.
- **Rationale:** AD-029 removed implicit capture's scoring authority (v19); v20a removed its last honest UI surfaces. What remained was a write-only pipeline: signals captured, profiles built, nothing read them. A capture layer with no consumer is pure liability — privacy surface, storage growth, code weight, and resurrection risk (the exact class AD-029's four incidents came from). Explicit gestures stay because they have live, honest consumers.
- **Considered:**
  - Keep capture dormant for a future re-enable: Rejected — AD-029's re-enable criterion (1) requires a REBUILT capture layer with one unified strength scale; the existing layer is the thing that criterion disqualifies. Reflog and git history preserve everything.
  - Also delete implicit `interactions` rows: Rejected — bootstrap-mode is currently held OFF by those rows (live probe 2026-08-17, post-#482: 713 interactions, 296 with |signal_strength| >= 0.3, all 296 implicit, effective_feedback_count = 98), and deleting them would flip bootstrap ON and change scoring. Open v20c question: should bootstrap-exit require EXPLICIT signal? That is a scoring change and needs a PIPELINE_VERSION bump.
  - Also clean `mcp-4da-server`: Deferred to v20c — its reads degrade gracefully on missing tables; its `CREATE TABLE IF NOT EXISTS` in `db.ts` may resurrect empty topic_affinities/anti_topics tables in 4da.db (cosmetic, cleaned in v20c).
- **Scoring inertness:** NO PIPELINE_VERSION bump. The bootstrap term is untouched and its input rows are kept; golden snapshots and simulation-asserted numbers are unchanged.
- **Date:** 2026-08-17
- **Status:** Final — amends AD-029 (partial adoption of its rejected "full removal" option); retires INV-071.
- **Code:** `ace/behavior/` (tracking, types, decay; `queries.rs` deleted), `ace_commands/interactions.rs`, `engagement_telemetry.rs`, `scoring/ace_context.rs`, `anomaly.rs`, `taste_test/continuous.rs` (deleted), `autophagy/decision_outcomes.rs` (deleted), `data_export.rs`, `standing_queries_suggestions.rs`, `developer_dna.rs`, `tech_radar_compute.rs`, `db/migrations.rs` Phase 105, `src/hooks/use-view-tracking.ts` (deleted), `src/store/feedback-slice.ts`.
- **Amended (2026-10-10, schema 125; no `PIPELINE_VERSION` bump):** the post-analysis hook (`scoring/analyzer.rs`) still wrote stability evidence from what 4DA itself SURFACED — every relevant item at score >= 0.6 recorded its title words as `topic_affinity` "surfaced" and its source as `source_pref` "producing" (`analysis_surface`, cue `recurrence`). That is the same class this AD removed: implicit capture whose signal is not the user — the app's own output read back as the user's preference, and "· producing" source chips are the "sources producing" vanity metric doctrine rule 3 bans. Measured on the founder snapshot (2026-10-09): 10,170 `analysis_surface` rows on 1,567 facets, 1,555 facets backed by nothing else, and 15 of 17 learned sources reading "producing". The writes are deleted; Phase 125 deletes those rows, the pre-AD-031 implicit `interaction`/`recurrence` residue (1,199 rows, all written 2026-08-12..17 by the scroll/ignore fallback this AD removed; it is what made java/ruby/aws/grpc read as "engaged" interests), and every auto facet left with no evidence. Pinned/forgotten facets are kept. Surviving facets get their evidence count, last-seen time and value (`producing`/`surfaced` -> the remaining evidence's kind) recomputed, and the stability rebuild marker is cleared so the next post-analysis hook recomputes lifecycles. Explicit capture and ACE cold-start seeding are unchanged; the Learned Preferences section stays hidden until real evidence exists (doctrine rule 6).

### AD-032: MCP tools/list Serves Real Schemas for Required-Param Tools
- **Decision:** In the MCP server's `tools/list` response, a tool whose JSON Schema declares `required` parameters serves its REAL `inputSchema`; tools whose parameters are all optional keep the slim `{"type":"object"}` with the full schema available as an MCP Resource (`4da://schema/{tool}`). The line is computed from the schema files at runtime (`schema-registry.ts::inputSchemaIfRequired`), never hand-maintained.
- **Rationale:** The all-slim design (a ~4500→~500 token optimization) assumed clients lazy-load schemas via MCP Resources; in practice most MCP clients never read Resources, so the five required-param tools (`record_feedback`, `decision_memory`, `agent_memory`, `check_decision_alignment`, `what_should_i_know`) were effectively uncallable — a client cannot construct a valid call without knowing the required params (GPT adversarial audit 2026-08-23, finding 7). Serving real schemas for exactly those five costs ~800 tokens; `{}` is already a valid call for every all-optional tool, so slim remains honest there.
- **Considered:**
  - Serve full schemas for all 14 tools: Rejected — ~1700 extra tokens per listing for information the all-optional tools do not need to be callable.
  - Keep all-slim and document the Resources path better: Rejected — documentation cannot fix clients that structurally never read Resources; the tools stay broken for them.
- **Date:** 2026-08-23
- **Status:** Final
- **Code:** `src/schema-registry.ts`, tests in `src/__tests__/schema-registry.test.ts`, in github.com/4DA-Systems/4da-mcp-server (`mcp-4da-server/` until 2026-10-04).

---

## Rejected Alternatives (Reference)

| ID | Alternative | Reason for Rejection |
|----|-------------|---------------------|
| REJ-001 | Electron | Too heavy for an ambient background tool |
| REJ-002 | External Vector DB | Violates local-first principle |
| REJ-003 | Server-side API keys | Privacy violation, liability |
| REJ-004 | Agent self-certification | Agents can fabricate confidence |
| REJ-005 | Light theme as default | Most developers prefer dark (opt-in light "Paper" theme shipped later) |
| REJ-006 | 3D universe as primary view | Contradicts ambient delivery philosophy; discovery vs delivery mode |
| REJ-007 | Remove universe code entirely | Code is clean, code-split, costs nothing unused; preserves optionality |
| REJ-008 | Keep BUSL-1.1 license | Adoption friction outweighs stricter protection period |
| REJ-009 | AGPL-3.0 license | Too restrictive for a desktop app, scares enterprise users |
| REJ-010 | Usage-based Signal pricing | Unpredictable costs scare BYOK users |

---

## Pending Decisions

*Decisions under active consideration.*

| ID | Topic | Options | Status |
|----|-------|---------|--------|
| — | (None currently) | — | — |

### AD-033: The Scoring Drain Is a Vector-Search Problem, Not a Scoring Problem

- **Decision:** Materialise the per-item context match (`item_context_cache`, schema 113) and maintain it INCREMENTALLY against a trigger-maintained context-corpus generation, rather than recomputing it on every re-score. Move the grounding filter into the vec0 partition key so that materialised value is a true top-K. Take the stale-version drain out of the analysis batch, stamp evidence for every item the scorer EVALUATED rather than every item that survived dedup, and trigger a drain-to-completion automatically when the backlog passes 5,000.
- **Rationale:** Measured on the live 53,000-item corpus, 2026-08-27:
  - Scoring one item costs 54.7 ms, of which **52.0 ms (95.8%) is a single sqlite-vec KNN**. All of PASIFA — topics, dependency matching across 143 packages, keywords, content DNA, the confirmation gate, every boost and ceiling — is the other 2.7 ms.
  - That KNN is a pure function of the item's embedding and the context corpus. **145 of 15,599 context chunks changed in fifteen days**, and of 600 sampled items, **zero** had a top-3 touching a changed chunk.
  - The v25+v26 arc was 17 commits and 4,392 lines; **none** were in `db/mod.rs`, `context_admission.rs`, `embeddings.rs` or `context_engine/`. The 96% term was provably invariant across that bump and was recomputed 47,000 times.
  - The in-cycle drain converted **5 of every 500** stale items: the batch layer deleted 831 of 1,458 scored results before the version stamp was written, and the drain items lost that contest systematically. Net 88 items/hour, 22 days to converge, 1.1% of the compute doing useful work.
  - `--engine-drain`, which converts 100%, cleared the same backlog in **22m07s** — but no code path could reach it; only a human typing a flag.
  - Verified after the change: the cache is **index-exact** on 400 real items both cold and after a context-corpus change that moved 352 of 400 top-3 lists, and the incremental merge propagated that change across all 53,752 items in **10 seconds** versus **560 seconds** for a full recompute.
- **Considered:**
  - *A plain generation-counter cache* (as first proposed): Rejected — it would have invalidated 100% of entries on those 145 chunk writes. The measurement that motivates the cache is a PRECISE invalidation, so the implementation had to be an exact delta-merge, not a version equality check.
  - *Lazy score-on-read:* Rejected previously and still rejected — threshold-before-rank surfaces (blind spots > 0.5, autophagy < 0.05, MCP) need scores for items that are never displayed.
  - *Binary quantisation of the context index (recommendation 6 as published):* **Rejected on measurement.** On this corpus, 768-bit codes with exact-L2 rescoring recover only **20% / 45% / 69%** of exact top-3 lists at 4x / 10x / 32x oversampling, and even at 32x, **10% of items get a different top-1** — a different grounding axis, a different score. Code embeddings cluster too tightly for sign-only quantisation. Fast (0.25 ms/item) and wrong is not a trade this product makes.
  - *An exact in-memory Rust f32 scan:* Measured **9.06 ms/item vs 29.78 ms** for sqlite-vec in a release build — exact, and 3.3x faster. NOT adopted: it is a second implementation of the most correctness-critical query in the product, and the cache already removes that scan from the steady state. Revisit only if the context corpus grows enough that a cold rebuild stops being a one-off (the current cold warm is ~9 minutes for 53,752 items).
  - *Per-axis epochs for every signal axis:* Deferred with evidence. The context axis needed materialising because it is 96% of the cost, and it is now epoch-scoped independently of `PIPELINE_VERSION` (the cache is keyed on the CONTEXT generation, so a scoring bump does not invalidate it). The remaining axes are collectively 2.7 ms/item — materialising them would save ~18 seconds on a whole-corpus drain. Registering an unconsumed axis registry would be dead code, which doctrine forbids. Revisit if a future axis acquires its own expensive input.
- **Date:** 2026-08-27
- **Status:** Final

### AD-034: A PIPELINE_VERSION Bump Declares a Blast Radius, Not a Release

- **Decision:** A `PIPELINE_VERSION` bump must correspond to a change in what `score_item` writes to `relevance_score`. Batch-relative changes (cross-encoder, dedup corroboration, diversity, per-source percentile, LLM advisor, final rank cap) write `top_score`/`rank_score` only and must NOT bump it. Where several scoring changes ship together, prefer landing them under separate bumps that each register a scoped epoch over bundling them into one unregistered bump.
- **Rationale:** v26 bundled five changes, one of which (`apply_source_share_diversity`) is a batch-relative ranking stage that provably cannot alter any stored `relevance_score`. Bundling forced the union of five blast radii onto the whole corpus and made the bump unregisterable, because no SQL predicate can bound the reach of the widest member. The version number should describe what was invalidated, not when it shipped.
- **Considered:**
  - *Keep bundling and rely on the drain being fast:* Rejected as the only mitigation — AD-033 makes a full drain affordable, but an affordable full drain is still strictly worse than a scoped one, and the discipline costs nothing at authoring time.
- **Date:** 2026-08-27
- **Status:** Final

### AD-035: Briefing Verdicts Are Structured and Bind Brief/Signal Display

- **Decision:** The narrated Brief's per-item filter verdicts — the ```` ```rejects ```` machine trailer the briefing prompt already requires, parsed fail-open and stored per-briefing in `brief_rejections` — bind the promoted display surfaces: the Brief tab's attention cards (`signalItems`/`topItems`), the Signal tab's Key Signals pools, and the "What You Would Have Missed" hero pick. Binding holds only while the verdicting briefing is the LATEST briefing AND younger than the briefing reuse window (4h, `BRIEFING_REUSE_WINDOW_HOURS`, #565) — a stale briefing binds nothing, and a newer briefing with no verdicts (e.g. the deterministic floor) unbinds everything. Binding is **demote-only**: a filtered item loses promoted placement but remains in the ordinary feed and in the briefing's own "Filtered Out" explanation; a kept item is NEVER promoted by the verdict. One deterministic exemption: items carrying backend-confirmed security truth (`is_critical_alert`, the OSV version-checked class) are never suppressed by a narration verdict.
- **Rationale:** Live audit 2026-08-31, founder instance, all on ONE screen: the AI briefing's prose said it FILTERED OUT the "DocSend alternative" article and the "Typebase" Show HN as noise/self-promotion, while the Brief hero cards and the Signal tab's "Affects You — Grounded in your dependencies" pool promoted the SAME two items as top ALERTs. Opposite verdicts, same screen. The structured verdict channel already existed (#214: trailer → `brief_rejections` → `apply_brief_rejection_demotions`) but bound only scored-feed ORDERING at analysis time: the promoted surfaces select client-side from `relevanceResults` and never read `excluded`, and a verdict recorded after the last scoring pass reaches nothing until the next full analysis — precisely the one-screen contradiction window. "One item, one verdict" requires the briefing's judgment to bind at display-selection time.
- **Considered:**
  - *Request a `{"kept": [...], "filtered": [...]}` block instead of the `rejects` trailer:* Rejected — the shipped trailer already carries the only half with a consumer. A kept-list would spend prompt and output tokens on data the demote-only contract deliberately never reads (verdicts never promote), and changing the trailer shape would obsolete a hardened, regression-tested parser for no consumer.
  - *Rely on the existing analyzer feed demotion alone:* Rejected — it runs only when scoring runs, so it structurally cannot bind the screen the briefing was just generated on, and the surfaces in question never read its output.
  - *Suppress by mutating stored results/scores in the backend:* Rejected — a display concern must not write score state (AD-034 blast-radius discipline), and an hours-lived verdict must not need a drain to expire.
  - *Exempt `strongly_grounded` items, as the feed demotion does:* Rejected for display binding — the audited items sat IN the grounded pool, so that exemption would nullify the fix for the exact observed defect. Only the narrower deterministic-security exemption (`is_critical_alert`) is kept: narration never outranks an OSV-version-checked vulnerability.
- **Fail-open guarantees:** a missing, malformed, out-of-range, or empty-reason trailer records NOTHING and the briefing renders exactly as today (#559's lesson: parsing must never kill the pipeline); a failed verdict fetch suppresses nothing; negative briefing age (clock skew) binds nothing; expiry is enforced backend-side (window check) and frontend-side (timer).
- **Scoring inertness:** display selection only — scores, `relevance_score`, and the feed's demote/expire path are untouched; NO `PIPELINE_VERSION` bump (AD-034).
- **Observability:** the backend logs the served verdict set (count + briefing age); the frontend logs each suppression with item ids; Key Signals shows a muted "{n} filtered by today's briefing" count when suppression is active.
- **Date:** 2026-08-31
- **Status:** Final
- **Code:** `src-tauri/src/brief_verdict_display.rs`, `src-tauri/src/db/brief_rejections.rs::get_latest_brief_verdicts`, `src-tauri/src/digest_commands.rs` (+ `briefing_prompt.rs` extraction), `src/hooks/use-brief-verdicts.ts`, `src/hooks/use-briefing-derived.ts`, `src/components/SignalsPanel.tsx`, `src/components/WhatYouWouldHaveMissed.tsx`, `src/store/briefing-slice.ts`.

### AD-036: The Preemption List Ships What the List Shows

- **Decision:** Two changes to `get_preemption_alerts`, both applied in the command's RESPONSE MAPPING (never to stored items — `EvidenceItem` stays the one canonical type, extended by a single transport field `evidence_total: Option<usize>`):
  1. **One visibility filter, backend-side.** The filter the view used to run client-side (locally dismissed ids — now passed as `dismissed_ids` — and per-package OSV alerts regrouped under their Upgrade Plan step) moved into `evidence::list_transport::preemption_visible_feed`, and the feed's `total`/`critical_count`/`high_count` are computed from its survivors. The view renders every item it receives and echoes the counts verbatim.
  2. **LIST transport trim.** Each item is trimmed to what the collapsed card renders: citations capped (plus the `version_context` strip) with `evidence_total` recording the real count; unrendered text (relevance notes, action tooltips) blanked; explanations byte-capped past the display clamp; `None`s/`false` lens flags/empty precedents omitted from the JSON; and the ranked Upgrade Plan tail beyond the UI's collapsed cap (25) held back behind a `full_plan` refetch. A new sibling detail command, `get_preemption_item_detail`, serves the complete item from the same cached feed when a card first expands.
- **Rationale:** 2026-08-31 live audit, two findings on one command:
  - `get_preemption_alerts` returned **304,868 characters** in one IPC response — 149 items at ~2 KB each, shipping full evidence arrays (9 rows behind a "Show 7 more" nobody had clicked), 200-char relevance notes the card never renders, four `null`s and six spelled-out `false` flags per item, and ~70 ranked plan steps collapsed behind a client-side "show more" that already had all the bytes. Measured on an audit-shaped fixture (calibrated to 309,882 bytes / 149 items), the mapped response is **56,362 bytes — 5.5x lighter** (`list_transport_tests.rs`, asserted ≥5x and <60 KB).
  - The header read "12 critical / 41 high / 120 alerts" while the same response said `total=149, critical_count=15, high_count=67`: the view filtered (dismissals, plan-covered duplicates) and the command counted the unfiltered vec. Two filter definitions, permanent drift — the 29-item gap was almost entirely the per-package OSV alerts every plan step regroups.
- **Considered:**
  - *A bespoke `ListEvidenceItem` DTO:* Rejected — doctrine rule 1 (one canonical type); a parallel struct is exactly the drift this schema exists to prevent. `evidence_total` + serde skips keep one type whose LIST serialization is a strict subset.
  - *Moving dismissal STORAGE backend-side:* Rejected for now — dismissals are a per-user UI convenience with a 7-day TTL; the command taking the id set as an argument gets count coherence without a storage migration. Revisit if dismissals ever need to sync across devices.
  - *Client-side count reconciliation (subtract dismissed/covered from the backend counts in the view):* Rejected — that IS the two-definitions bug with extra steps.
  - *Paginating the whole list:* Rejected — the tiers render fully and must not flicker in; only the plan tail is both ranked and collapsed, so only it is held back.
- **Date:** 2026-08-31
- **Status:** Final

---

### AD-037: Embedding Axes Are Calibrated Against the Live Corpus, and Caps Above the Line Are Verdict Gates

- **Decision:** PIPELINE_VERSION 29 (2026-09-04), the remediation of the scoring-pipeline adversarial investigation (`.claude/plans/scoring-pipeline-adversarial-investigation-2026-09-04.md`). Four rules:
  1. **The two embedding axes are calibrated against the LIVE corpus at scoring-context build** (`scoring/corpus_calibration.rs`), never against a per-model table alone. The context axis feeds COSINE (converted exactly from the stored unit vectors' L2 distance) into a sigmoid fitted so the corpus 75th percentile of top-1 similarity is "confirmed" and the 95th is "strong"; the semantic ACE boost is the TOP-3 mean stack similarity with the corpus median as its zero pivot and the 90th percentile at the confirmation threshold. The per-model sigmoid remains only as the cold-start fallback (`min_sample`), and every build logs which one is active.
  2. **Any cap that sits above the relevance line is also a verdict gate.** Zero-engagement UGC (capped 0.50) and ungrounded REGISTRY advisory rows (osv/cve, capped 0.35 whatever the ecosystem — v30, 2026-09-05; editorial security stories stay under the 0.44 awareness cap and are decided by score) are categorically not feed-relevant, exactly the v18 registry-release shape. A cap alone bounds RANK; membership is decided by the verdict.
  3. **A stack the user's manifests declare is their stack.** Detected languages define `primary_stack` regardless of confidence decay; the domain profile reads detected tech by its STORED (lowercase) category; the off-stack suppressor never fires on a TECHNOLOGY the user declared as an interest (a generic interest such as "security" shields nothing); dependency names come from the git-scoped set scoring uses. A run with no stack at all carries `ace_profile_thin` in `degraded_inputs` and is treated as systemically degraded at the persist boundary.
  4. **Security "Affects You" needs a positive version verdict.** The OSV mirror's structured ranges decide `is_version_affected` first (the matcher Preemption already trusts); the cve writer carries ranges and the fixed version for the text fallback; a grounded advisory without a positive verdict is an Alert / `likely_affected`, never Critical. A grounded registry advisory whose installed version is CONFIRMED outside the affected range (at or past the fix) leaves Signal — capped at the registry-ungrounded tier and verdict-gated, the rule-2 shape (v31, 2026-09-06: two Hono advisories fixed below the installed 4.13.3 sat in the feed at 0.88 with their priority already at "watch"); Preemption keeps it as "you are on a fixed version". The version verdict is computed once, before the Signal verdict, and read by the priority pass.
- **Rationale:** Measured live on 2026-09-04: the context axis confirmed on 87.7% of the corpus and 100% of the feed (political headlines at 0.73–0.82) because `1/(1+L2)` was fed into a cosine sigmoid, so the 2-signal gate was a 1-signal gate and "Similar to your code in main.rs" was the explanation on a dog-charity job ad; the semantic boost reached its threshold on 0 of 20,014 items (the v26 top-3 fix had been reverted before its squash and the note in `scoring/mod.rs` described code that never landed); 128 feed items sat at exactly the 0.50 UGC cap and 20 of 24 feed security items matched no dependency, both because the caps sat above 0.40; `rust` was absent from the domain profile (a capitalized `IN ('Language', …)` list matched the lowercase stored category zero times, and the promoted-tech path decays a language below its floor after seven idle days) so 60,684 of 70,823 items were scored with the user's primary language off-stack in one drain hour; `is_version_affected` was NULL on 746 of 746 security breakdowns (the cve writer emitted no range and no fix) so hono 4.13.3 paged Critical against advisories fixed in 4.12.34 while relay's genuinely vulnerable jsonwebtoken 9.3.1 was never seen.
- **Considered:**
  - *Retuning the per-model sigmoid table:* Rejected — the defect was the input unit and the corpus, not the numbers; nomic's compressed cosine range makes any fixed threshold wrong for some corpus. Calibrating against what is actually ingested is the only model-agnostic definition of "closer than usual".
  - *Lowering the UGC cap below 0.40 instead of gating the verdict:* Rejected — the v18 lesson: caps get out-voted by post-cap offsets/boosts; the verdict gate is score-independent. The cap stays at 0.50 for ranking so an engaged post's earn-back path is unchanged.
  - *Keeping off-stack advisories in the Signal feed as an "awareness" tier:* Rejected for Signal (operator decision 2026-09-04) — they remain on Preemption via the OSV matcher, which is the surface built to show them.
  - *Keying the ungrounded-advisory gate on domain relevance (v29):* Shipped, then replaced in v30 (2026-09-05) by the SOURCE CLASS. Live, 174 registry rows (cve 98, osv 76) scored at or above the line with only 17 grounded and 132 at the identical 0.46, and 16 of the 20 feed security items were on-ecosystem registry rows (axios ×5, Orval ×3, Hubuum ×3), 15 without a CVSS — a registry row's only relevance evidence is the dependency graph. Gating EVERY ungrounded advisory was implemented first and measured by the persona guards (every security item there is editorial): python_ml recall fell to 0.286 (< 0.31) and devops_sre to 0.273 (< 0.35), because a Kubernetes API-server RCE or a PyTorch pickle RCE IS that developer's signal. So: registry rows the graph cannot ground are gated whatever the ecosystem; editorial security stories stay content under the 0.44 awareness cap, decided by score. No persona label was changed.
  - *Counting a same-token interest+ACE pair as one gate axis:* Rejected by measurement — implemented, then removed in the same PR when the synthetic persona guards collapsed (rust_systems recall 0.625 → 0.100; all ten personas failed). A persona's interests are its active topics by construction, so the rule silenced the ACE axis outright rather than the one-token chatter it was aimed at; that chatter is handled by the verdict gates and classifier fixes instead.
  - *A benchmark that asserts score bands only:* Rejected — 32 of 87 bands straddled the line and six contradicted their label while CI stayed green. Scenarios may now pin the VERDICT (`verdict_pinned`, ±0.03 noise margin); the `verdict_fence` category holds the ten live false positives and two twins at a 100% floor.
- **Date:** 2026-09-04
- **Status:** Final

### AD-038: Every Materialized Verdict Converges in Both Directions, and the Verb Is Evidence

- **Decision:** PIPELINE_VERSION 32 (2026-09-06), from the post-v31 surface-reliability audit (`.claude/plans/surface-reliability-verification-2026-09-06.md`). Four rules:
  1. **A repair lane that can only demote is half a lane.** `feed_relevant` now has a promotion path on the reconcile cadence (`Database::promote_risen_verdicts`): a row the CURRENT pipeline scores at or above the line with no verdict gets its first verdict; a row a SUPERSEDED pipeline rejected (`stale_version`, `score_sunk_in_version`, or unreasoned) is written as an unreasoned flip, which the persist boundary defers to `feed_verdict_pending` for the LLM judge drain to adjudicate. Reasoned rejections by the current brain (`llm_reject`, `duplicate_curated`, `pending_retries_exhausted`), current-version verdicts, non-score provenance and rows with a pending flip are never candidates. `demote_curated_twins` retires later copies of a story the feed already holds; the earliest keeps the slot.
  2. **Derived state with no epoch stamp is invalidated by the write that supersedes its inputs.** A version-changed evidence write clears `rank_score` / `rank_factors` / `rank_scored_at`; `RANKED_ORDER_EXPR`'s fallback to the fresh evidence score is the honest order until the batch re-ranks.
  3. **The verb is evidence.** Only a REGISTRY advisory row (osv / cve) may say a dependency is "affected". An editorial item that names the package reads "Security story names your dependency X" in both the explanation chain and the necessity reason. Necessity, urgency and score are unchanged by the verb.
  4. **An id table is complete when it covers what the sources write.** `extract_advisory_id` recognises GHSA-, CVE-, RUSTSEC-, PYSEC-, GO- and OSV- ids (a digit must follow every non-GHSA prefix), and the text fallback parses RustSec's per-branch `Fixed in:` list: at or past every fix is not affected, below every fix is affected, between is unknown.
  5. **Preemption, Blind Spots and Knowledge gaps take structured proof, not title words** (companion PR, no version bump). A signal chain grounds on a linker row of registry/advisory kind, a registry title whose subject IS the package, or an advisory `Affected:` line naming it — never a bare title word (the chain survives as capped, unverified awareness). An upgrade step says "Upgrade" only when a fixed version exists ("No fix published for X" otherwise, and "fixable now" needs something to bump to); maintenance notices (no fix, no CVSS, unmaintained/deprecated text) fold into ONE Watch item. A knowledge-gap citation from a registry advisory needs the linker's `Affected:` proof, a confirmed-not-affected row is not a gap, and Critical needs a grounded, unresolved advisory among the citations. An ambiguous name's title hits are tallied apart and never counted as signals; unread releases and analyses cap at Medium and a single unread release is a Watch.
- **Rationale:** Measured live 2026-09-06 after the v31 drain (76,061 items, 317 feed rows): 915 rows scored ≥ 0.40 held no relevant verdict (178 never judged, 331 `stale_version`, 137 `score_sunk_in_version`, 269 unreasoned — 721 of them from a superseded version), including "Announcing Rust 1.98.0" at 0.90 and four grounded tokio advisories at 0.88–0.90; 285 of 317 feed ranks predated the v31 score, 12 inflated by up to +0.37; those four tokio rows were RUSTSEC-titled and so never reached the OSV mirror, and their `Fixed in: 1.18.5, 1.20.4, 1.24.2` defeated the single-version parse, while Preemption's matcher already knew the installed 1.53.1 was clear; "Security advisory affects react in d:/4da" was rendered for an npm-worm story whose only link to react was "React Query Codegen" in its title; two stories held five feed slots between them; and every headless drain left the startup watchdog's running marker behind, so the next GUI start reported a crash that never happened. On the other surfaces the same day: 5 of 35 Preemption alerts were chains grounded by a title word (`which` on "Which app should I use?", `openai` on a Reuters legal story, `typescript` on a calendar library); 14 of 30 upgrade steps were RustSec maintenance notices with no fixed version rendered "Upgrade gtk — clears 1 advisory" and rsa's Marvin attack (no fix exists) read "Fixable now"; 43 of 87 coverage gaps were HIGH from a single unread release and `image (crates.io)` reported 460 releases off one SID advisory row; 3 of 5 knowledge gaps were wrong (`hmac` off a PHP Phalcon CVE, `hono` off `@hono/oauth-providers`, `lettre` at its fixed version).
- **Considered:**
  - *Promoting risen rejections immediately with a new reason code:* Rejected — the demote-only doctrine (AD-Phase-101) exists because promotion is not a per-item decision. Deferring the flip to the judge drain gives it the batch-independent second opinion the doctrine asks for (judge MCC 0.728 vs labels, 2026-09-02), and a never-judged row is a FIRST verdict, which the boundary already applies immediately.
  - *A full curation re-run over the risen set:* Rejected — it would rebuild the scoring context on every cycle for a set that is empty in steady state; the promotion pass is SQL plus the twin check.
  - *Stamping the rank with its own epoch instead of clearing it:* Rejected — the rank is a batch-layer ordering of the evidence and has no meaning across a re-judgement; a stale-but-stamped rank would still need a consumer-side filter on every ranked surface.
  - *Registering v32 as a scoped epoch:* Rejected — rank staleness is corpus-wide and the verb change touches every security-factor row whatever its source; no positive-form predicate covers either.
- **Date:** 2026-09-06
- **Status:** Final

### AD-039: The Display Set Follows the Durable Verdict, and a Classification the Scorer Computes Is Written at Score Time

- **Decision:** 2026-09-07, PRs #622 and #623 (no pipeline-version bump; schema 119). Three rules, extending AD-038 from the durable columns to what the user is shown:
  1. **The display set converges on the durable verdict, demote-only.** After the persist boundary and verdict reconciliation on the single cycle boundary every foreground / scheduled / headless path reaches (`analyze_cached_content_inner`), each result the cycle calls relevant whose row carries `feed_relevant = 0` is demoted in `AnalysisState::results` — `relevant = false`, `excluded = true`, `excluded_by = "verdict:<reason>"`, namespaced like `brief:` so only this pass ever lifts it (`analysis_verdicts::converge_display_on_durable_verdicts`, backed by `Database::durable_rejections`). A durable ACCEPT never promotes a display row — promotion is the batch decision the cycle already made (AD-038 rule 1) — except to lift a demotion this pass wrote once the verdict stops rejecting the row (a deferred flip the next run confirmed, a judge promotion). Never-judged rows (`feed_relevant` NULL) and rows a user or anti-topic rule excluded (they already carry `relevant = false`) are untouched. A Brief demotion does NOT shield a row: `brief:` is an ordering verdict that keeps `relevant = true` (AD-035), so a durable rejection outranks it and replaces the exclusion; and every list reads the one surfaced-signal predicate (`isSurfacedSignal`: relevant AND not excluded) that the header reads — the Brief's review queue read `relevant` alone and listed the Brief's own rejections, five of them durably `llm_reject`, at the top by rank (adversarial audit, 2026-09-07 11:2x). Carried-over rows on a differential run are covered too — exactly the ones the persist slice deliberately does not re-write. Consequence accepted: an item a previous cycle's scorer rejected that now clears the line waits the same one confirming run in the review queue that it already waited in the feed (Phase 109 damping); a brand-new item shows immediately.
  2. **A column the scorer classifies is written at score time.** `source_items.content_type` is the scorer's classification (`breakdown.content_type`), written with every persisted score as `COALESCE(json_extract(breakdown, '$.breakdown.content_type'), content_type)`; ingest only seeds an initial value. The classifier is a pure function of title, content and source, so it is written on hysteresis-suppressed writes too. Schema 119 backfilled every explained row (78,388 live).
  3. **An LLM-backed IPC command carries the long-running budget.** `assess_blind_spots_with_ai` joins `LONG_RUNNING_COMMANDS` (120 s). Any command whose backend can legitimately exceed the 30 s default must be listed, with a fake-timer test that fails without the entry (`src/lib/commands.timeout.test.ts`).
- **Rationale:** Live 2026-09-07 on the founder instance. "Rust has become a spiritual experience" (r/rust, evidence 0.90) sat second in the Brief's review queue and led the free brief while its row carried `feed_relevant = 0`, `feed_verdict_reason = llm_reject` at v32; 13 of the 220 rows the app showed as relevant carried a durable rejection (11 `llm_reject`, 1 `duplicate_curated`, 1 unreasoned). The cycle's `relevant` flag goes through the verdict persist boundary, which can decline it, and the judge drain and reconciliation rewrite verdicts between cycles — but nothing carried any of that back to the in-memory results that the review queue, `generate_free_briefing`, the morning-briefing candidates and the "to review" count all read. The Signal feed reads the column and was right. `content_type` was NULL on 509 of 609 feed rows and 49,349 of 78,244 items because only ingest ever wrote it, so the epochs predicate and the knowledge-gap exclusions read "unclassified" for 84% of the feed. The Blind Spots AI triage returned ok after 35,085 ms while the wrapper had already thrown at 30 s, so the tab showed "Assessment failed — try again" over a result the backend had cached. After activation: the first cycle logged `demoted=4 restored=0`, later cycles 2 and 1; at audit time 234 relevant rows with 0 durably rejected, 19 held rows all durably rejected (18 `llm_reject`, 1 `duplicate_curated`), 0 near-miss overlap; NULL `content_type` 0 of 79,313 with the persist path holding on new rows; the triage completed in 37,556 ms and rendered "Assessed by claude-sonnet-4-6".
- **Considered:**
  - *Filtering at each surface (free brief, review queue, briefing candidates, header):* Rejected — four consumers today and every future one would need the same predicate; one choke point on the cycle boundary is the only place all paths share.
  - *Promoting display rows on a durable accept:* Rejected — promotion is a batch decision (dedup, diversity, rerank) the cycle already made; the durable column can only say "this row is not curated", never "show it".
  - *`COALESCE(content_type, breakdown)` — keep the ingest value when present:* Rejected — a stale ingest value would never be corrected, and the scorer's classification is the one every multiplier applied; the score's explanation and the column would disagree forever on those rows.
  - *A pipeline-version bump so the drain backfills `content_type`:* Rejected — no scoring rule changed; a 77k-row re-judge and rank invalidation for a persistence fix.
  - *Raising `DEFAULT_TIMEOUT_MS` for every command:* Rejected — the 30 s default is what surfaces a genuinely stuck backend; the budget is per command, by evidence.
- **Amended (2026-10-04, feed admission hygiene; no `PIPELINE_VERSION` bump, no schema change):** two rules on what the feed admits, both read by source type from `sources::feed_admission`. (a) **A source can be fetched without being admitted.** `FEED_EXCLUDED_SOURCES` (reddit, lemmy, youtube — 0 of 20 useful on AI-labelled gold over the shown list that day; earlier runs reddit 1 of 8, 1 of 12) is a durable verdict reason, `source_not_in_feed`, written at THE persist boundary for every promotion lane (serendipity included) and by a reconcile sweep over held rows (curated, `awaiting_judge`, pending flips); the display set converges on it through rule 1. Rows stay fetched and scored, so trends, Blind Spots, knowledge gaps and search keep them; the judge no longer spends calls on them. (b) **News leaves the live list after a window, on the display set only.** A surfaced news row (the sources the news max-age table bounds) whose effective date — `published_at`, else first ingest — is older than 21 days (Lobste.rs 14) is demoted in `AnalysisState::results` with `excluded_by = "aged:<n>d"` (`analysis_display_window`), after the durable convergence; registries, advisories, research and `is_critical_alert` rows are exempt. It is NOT a durable verdict: every database consumer of the curated corpus already windows by age (content graph 7/14/30d, the Brief's facts), and writing one would rewrite curated history because time passed — the reason `stale_news` judges age at ingest. Age only grows and nothing lifts an `aged:` exclusion, so it cannot flap. Window from live engagement: 443 of 471 news-item interactions within 1.3 days of publication, none between day 7 and day 30. Measured on the 269 rows the app showed at 09:35 UTC: (a) removes 15 (reddit 11, lemmy 2, youtube 2), (b) removes 12 RSS rows aged 24–74 days (TWIR 667/668, Rust 1.98.0, rustup 1.29.1); the oldest news row kept is 18.8 days.
- **Open (recorded, not decided):** a same-version evidence move leaves a stale rank (`77252`: rank 0.94 from 2026-09-06 16:54 while the evidence re-scored to 0.75) — AD-038 rule 2 clears ranks only on a version change, and the batch re-rank covers only that run's survivors; the knowledge-gap "notably" citation takes the first weighted item rather than the registry row; `signal_priority = advisory` on an r/rust opinion post classified `tool_discovery`.
- **Date:** 2026-09-07
- **Status:** Final

---

### AD-040: One Vulnerability, One Severity, and Only Exposed Installs Are Findings

- **Decision:** 2026-09-07, adversarial audit #2 (schema 120; no pipeline-version bump — no evidence score changes, only what is asserted about it). Five rules that every dependency-intelligence surface (Preemption, the upgrade plan, Blind Spots coverage gaps, knowledge gaps, the Brief's security banner, the AI brief's CONFIRMED SECURITY input, and the MCP tools) obeys:
  1. **One vulnerability is one finding.** The OSV mirror stores one row per id and OSV publishes the same bug as GHSA + RUSTSEC (+ CVE). Rows are clustered by alias identity (`osv::identity::cluster_by_vulnerability`: union-find over id ∪ `aliases`; rows synced before Phase 120 fall back to same package + same fix + same normalised story) and every count, citation and grade reads the clusters. The GHSA record leads a cluster.
  2. **One severity vocabulary, taken from the advisory.** The tier of a cluster is its highest CVSS band, else the source's curated label (`database_specific.severity` — GitHub-reviewed advisories carry one even when their CVSS block is an unscorable v4 vector), else nothing (`osv::identity::cluster_severity_tier`). Preemption urgency, upgrade-plan urgency, the knowledge gap's tier (Critical only for critical/high while exposed; High otherwise), and the Brief's security fast-path priority (Critical for critical/high/ungraded, Alert for medium, Advisory for low) all derive from it. A surface never grades an advisory by its own keyword heuristic while the source has graded it.
  3. **A security signal exists only while the install is exposed.** A linked advisory counts toward a coverage gap, a knowledge gap or a project attribution only when the installed version of THAT project is inside the advisory's range (`knowledge_decay::still_vulnerable`, `affected_project_paths`, `pipeline_v2::mirror_affected_projects`). A patched install with an unread advisory is reading material graded on volume. Unknown installed version stays conservatively exposed.
  4. **A registry row is a release of its subject and a citation of nothing else.** `crates.io: axum-stack v0.1.0` is not an axum release; `crates.io: code-split-plugin-typescript v1.0.0-alpha.4` is not a typescript version update; a release at or below the installed version is not a NEW release. Editorial titles announce a version only when the version literal follows THIS dependency's name (`title_announces_version_of`; `-`/`_` are name characters). An editorial security story that names a package links as a title heuristic, never as `advisory` proof (`dep_linker`, Phase 120 demotes the standing rows).
  5. **A verdict about another row is withdrawn when that row leaves.** `duplicate_curated` is a claim that an earlier copy holds the slot; when no curated twin exists the verdict is cleared (not flipped) and the risen sweep judges the row on its own score (`Database::withdraw_orphaned_duplicate_verdicts`). Continuity text fed back to the AI brief is stripped of self-made age counters (`briefing_seals::strip_age_counters`), CONFIRMED SECURITY carries the only honest age ("first seen by 4DA <date>") and says "no fix published" where there is none, and the prompt forbids inventing ages or fixes.
- **Rationale:** Live 2026-09-07 on the founder instance, every one measured: Preemption's #1 HIGH item read "clears 2 advisories" for one quinn-proto bug (GHSA + RUSTSEC twins), glib likewise; jsonwebtoken's GHSA-h395-gr6q-cpjc (GitHub MODERATE, CVSS v4 vector, score NULL in the mirror) was "Critical" on the Brief banner, the knowledge gap and the Signal tab and "medium" on Preemption and both MCP tools — one advisory, four severities; Blind Spots said HIGH "security signals unreviewed" for hono 4.13.3 (every advisory fixed ≤ 4.12.34), lettre 0.11.22 (= the fix) and react 19.2.7 (OSV-clean), and the AI triage then told the user to "review before upgrading"; the knowledge gap and banner named "relay (+1 more)" for a bug only relay's 9.3.1 carries (the other project runs the fixed 10.4.0); "axum — 32 new releases in 30 days" counted seven `axum-*` crates for a crate that shipped once in April, and "sha2 — 2 new releases" counted the 0.11.0 the user runs; the stripe gap's "notably" line cited a Mastodon post about another product as its "version update" (the word "updates") while `npm: stripe v22.6.1` was filed as a discussion; "This Week in Rust 666" vanished from a feed listing 660–665 and 667 after its twin chain collapsed (11 such rows); five consecutive AI briefs said the same advisory was "past day 20, 21, 22, 23, 24" two to three hours apart and told the user to "bundle the rsa Marvin fix" for an advisory with no fix.
- **Considered:**
  - *Deduplicating aliases only in the MCP (where OSV returns them live):* Rejected — the app's mirror is what Preemption, the plan and the gaps read; without stored aliases the app would keep double-counting while the MCP did not, one more surface disagreement.
  - *Grading by summary keywords ("authorization bypass" → High) everywhere:* Rejected — the source graded the advisory; a keyword heuristic that outranks it is exactly how four severities arose.
  - *Hiding security signals for patched installs entirely:* Rejected — an unread advisory for a dependency you use is still reading material; it is graded on volume, not on exposure.
  - *Substring-matching registry subjects with the -/_ rule only:* Rejected — `axum-stack` still matches; the subject must EQUAL the dependency.
  - *Flipping an orphaned duplicate straight to relevant:* Rejected — the row was never judged on its own merits; a first verdict through the persist boundary (twin-checked again) is the doctrine's path.
  - *A pipeline-version bump:* Rejected — no evidence score changes; the security fast-path PRIORITY is display classification and is re-derived on the next score of the affected rows.
- **Open (recorded, not decided):** release rows whose version is at or below the installed one still score "New release in your stack" in the Signal feed (PR 2, PIPELINE_VERSION 33 — the coverage-gap counter no longer counts them); lockfile-only crates never compiled on the host (quinn-proto, anyhow, openssl in `victauri-gauntlet`) are still "version-confirmed" (PR 3); the MCP's `since_hours` window and cold-start scan are fixed in the companion MCP change.
- **Date:** 2026-09-07
- **Status:** Final

---

### AD-041: A Release Is New Only Against the Installed Version; A Signal Needs a Dependency Edge

- **Decision:** 2026-09-08, adversarial audit #2, PR 2 (PIPELINE_VERSION 33 — evidence scores change, the whole corpus re-judges). Four rules for release intelligence and the signal lane:
  1. **A release row announces a version, and "new" is measured against the install.** The announced version is read from the title (`scoring::release_version::announced_release_version`: the registry subject's version, or the literal after THIS dependency's name in an editorial title; "5.9 Beta" → 5.9.0-beta, so a train orders beta < rc < final). When EVERY project that carries the dependency already runs that version or newer (`already_installed`, from `user_dependencies`; an unknown install never hides a release), the row is held at the superseded ceiling, is not `relevant`, and carries no necessity — the same treatment as a 24-month-old release. Unknown installs stay new.
  2. **A release train keeps one row per line.** The reconcile pass (`Database::reconcile_release_train`, every cycle) groups curated `release_notes` rows by (dependency, registry-or-editorial) and demotes a curated row with a newer curated version on the same line (`VerdictReason::SupersededRelease`, major line; minor line for 0.x); a superseded row whose newer sibling later leaves the feed is withdrawn (cleared, never flipped) and re-enters on its own score. "Announcing TypeScript 5.9 Beta / 5.9 RC / 5.9 / 6.0 Beta / 6.0 RC / 6.0 / 7.0 Beta / 7.0 RC / 7.0" is three rows.
  3. **A signal above Advisory needs a dependency edge; a negated keyword is no keyword.** The classifier (`signals`) drops a keyword that a negator precedes within three tokens ("not a breaking change", "no longer vulnerable"), and caps any signal type at Advisory when no corroborated dependency match exists — the rule SecurityAlert already had applies to BreakingChange, Deprecation, Migration and the rest. A ToolDiscovery with no dependency edge is emitted only when its title names a declared technology (`pipeline_v2::classify_signals`), with the classifier's own "connects to your <tech> stack" line; otherwise the item keeps its score and loses its signal.
  4. **"Similar to your code" is shown only where the number discriminates.** The explanation chain renders the code-similarity factor at ≥ 0.80 (`explanation_chain::CODE_SIMILARITY_DISPLAY_FLOOR`); the scorer keeps using the KNN score from 0.45 as before — only the CLAIM to the user moves.
- **Rationale:** Live 2026-09-07: twenty of fifty-one "New release in your stack" rows announced a version the user already ran (sha2 0.11.0, ed25519-dalek 3.0.0, tracing 0.1.44, TypeScript 5.9 against 5.9.3) — nothing compared announced with installed, the only superseded rule was age; the nine-row TypeScript train sat at 0.76–0.90; rustup 1.29.1 was a `breaking_change` Alert for a post that said "not a breaking change"; "Similar to your code (67–74%)" appeared on 115 of 236 explained items, a band where the KNN score does not separate relevant from irrelevant (the 0.45 threshold is the scorer's floor, not a claim the user can act on); all three "New tool spotted" signals were for other stacks.
- **Considered:**
  - *Tightening `superseded_months` (24 → 6):* Rejected — age is the wrong axis; a two-year-old release the user has not adopted is still new to them, and a two-week-old one they run is not.
  - *Collapsing the train at fetch time (skip pre-releases):* Rejected — the pre-release IS the news until the final ships; the verdict lane already knows how to hold and release a slot.
  - *Dropping ungrounded ToolDiscovery entirely:* Rejected — a fresh Rust testing framework for a declared Rust developer is a discovery with no dependency edge by construction; declared technology is the honest second route.
  - *Raising the KNN scoring threshold to 0.80:* Rejected — the score contribution is calibrated by the persona simulations at 0.45; only the displayed claim was dishonest.
- **Amended (2026-10-02, registry release hygiene; no `PIPELINE_VERSION` bump — the pin epoch carries `reexamination::RELEASE_GRADE_RULES`, so only dependency releases re-judge):** live, the feed held 54 registry releases. (a) **A project that builds a package is not a pin of it** (`scoring::release_ownership`): its own `[package]`, a member of the workspace that publishes it, or a path dependency — read from the lockfile, where Cargo writes no `source` for those. `victauri-core/-macros/-plugin/-test v0.9.0` were "breaking upgrades" graded against the victauri workspace's own members on 0.8.8; the one real pin (a sibling project's bridge, 0.8.4) is still graded and named. A package only its own workspace carries is not news. (b) **A graded release decides "already installed" from its grade** (`ReleaseGrade::not_news`), not from the name-wide version list. (c) **Rule 2 is narrowed for registry rows:** a registry release yields to ANY newer curated final of the same package in the same registry (keyed by the title's package, not `matched_deps[0]`), across lines — `fastembed 6.0.0`/`7.1.0`, `lopdf 0.44.0`/`0.45.0`, npm `stripe 22.6.2`/`23.0.0` each held two slots; a newer pre-release supersedes nothing. Editorial announcements keep one row per line. (d) The graded explanation names the move and the project ("Breaking upgrade: victauri-core 0.8.4 → 0.9.0 (bridge/src-tauri)"). Measured and NOT changed: the other 13 of the 17 rows the audit counted as "a version you already run" (tokio 1.53.1, react/react-dom 19.3.0, axum 0.8.9, uuid, notify, regex, reqwest, sha2, ed25519-dalek, ureq, base64, syn) are current in 4DA, but every one has a sibling project that declares the package DIRECTLY and lags (the gauntlet, victauri and a sibling workspace on tokio 1.52.x, navcal and a sibling bridge on react 19.2.x, a sibling workspace on axum 0.7.9, …) — correct by this module's doctrine, and the grade's re-examination already follows pin moves (`user_dependencies` was scanned 47 minutes after #780 moved tokio). They now say for whom.
- **Amended (v34, 2026-09-08):** two live findings after the v33 drain. (a) The already-installed check reads the registry SUBJECT's installed copies first (the route that grounds the row), because a crate named by an English word (`tracing`) never gets a corroborated edge. (b) Mirror lookups are by advisory id, aliases included, and the ADVISORY's ecosystem selects which project copies count — the scorer's name-merged edge may carry another manifest's ecosystem (`jsonwebtoken` in Cargo and npm). PIPELINE_VERSION 34.
- **Date:** 2026-09-08
- **Status:** Final

---

### AD-042: Backoff Is Announced by the Server and Escalates on Repeat

- **Decision:** 2026-09-08, adversarial audit #2 (schema 121; no pipeline-version bump — nothing about scoring changes, only when we are allowed to knock). Four rules that every source adapter, the shared retry layer and both circuit breakers obey:
  1. **The server's `Retry-After` is read, and it wins.** `sources::parse_retry_after` handles both RFC 9110 forms (delta-seconds and HTTP-date, a past date being `Some(0)` rather than a parse failure), capped at 6 hours. `classify_http_response` — which replaces the status-only `classify_http_status` at all 23 adapter call sites — carries it into `SourceError::RateLimited { retry_after_secs }`. `fetch_with_retry` sleeps for the announcement instead of the fixed 30s guess. Stack Exchange, whose cooldown arrives in the JSON body rather than a header, feeds the same field.
  2. **A 503 is an outage unless it names a cooldown.** `503` + `Retry-After` is a server asking us to wait and classifies as rate-limited; a bare `503` stays a network error. Collapsing the two would hide real breakage behind a long, quiet backoff.
  3. **An unaffordable wait is the breaker's job, not the retry loop's.** A fetch may sleep at most `RATE_LIMIT_WAIT_BUDGET_SECS` (120s) in total across its rate-limit backoffs. An announcement that does not fit returns immediately, carrying the hint, rather than burning attempts — sleeping through it starves the cycle and retrying before it elapses is the hammering the limit exists to stop.
  4. **The circuit cooldown escalates, and the announcement floors it.** `db::sources::circuit_cooldown_secs` is the one ladder — 10 min, 60 min, 6 h — indexed by `circuit_reopen_count`, the number of half-opens that earned no success. A stored `retry_after_secs` raises the cooldown but never lowers it. One success resets the ladder. BOTH breakers use it: the per-feed breaker's unexplained hard 30 minutes is gone.
- **Rationale:** Live 2026-09-07 on the founder instance, arXiv sat in a `circuit_open` loop with no end: the breaker opened at 5 consecutive failures, half-opened after a FIXED 10 minutes, was hammered again, and re-opened — indefinitely. Nothing in the codebase read the `Retry-After` header on any source (only `embeddings_providers/openai.rs` did, for a different purpose), so arXiv's 429/503 announcements were discarded at `classify_http_status`, which took a bare `StatusCode` and never saw the headers. The retry layer's fixed `RATE_LIMIT_BACKOFF_SECS = 30` and the breaker's fixed 10 minutes were both guesses standing in for a number the server was already sending us. The 10-minute source breaker had no direct test at all, which is how a permanent retry loop stayed invisible.
- **Considered:**
  - *A new `RateLimitedFor(u64)` variant beside the existing `RateLimited(String)`:* Rejected — every `matches!(e, SourceError::RateLimited(_))` early-bail across reddit/mastodon/twitter/pypi/crates_io would silently stop matching the new variant, a behaviour regression with no compile error. Making `RateLimited` a struct variant forces the compiler to walk every one of the ~40 sites.
  - *Extending `classify_http_status` to take a `HeaderMap` in place:* Rejected in favour of a `&Response` sibling — the adapters already hold the response, and passing headers separately invites a site that passes the status of one response and the headers of another.
  - *Sleeping for whatever the server announces, however long:* Rejected — a 6-hour hint would hold a fetch worker for 6 hours. The breaker is the cheap place to wait; the retry loop is not.
  - *Letting `Retry-After` shorten an escalated cooldown:* Rejected — it is a floor, not an override. A source that has failed through three tiers is not talked back to a 30-second knock by one header.
  - *Documenting why the per-feed breaker keeps its own 30 minutes:* Rejected — there was no reason, only drift. Two contradictory constants for the same idea is the defect, not a thing to annotate.
  - *A pipeline-version bump:* Rejected — no evidence score changes; this governs fetch scheduling only.
- **Open (recorded, not decided):** the in-memory `AdapterFailureTracker` and the DB breaker still count failures independently within a cycle; a source whose announcement exceeds 6 hours is capped rather than parked for the full window.

---

### AD-043: A Finding Needs a Compiled Path; A Dormant Project Is Named, Not Hidden

- **Decision:** 2026-09-08, adversarial audit #2 PR 3 (schema 122; no pipeline-version bump — no evidence score changes, only what is asserted about the evidence). AD-041 landed with PR 2 of the same audit and AD-042 is reserved for its remaining sibling, so this claims 043. Four rules:
  1. **A dependency finding needs a compiled path on THIS host.** `Cargo.lock` is a superset in two independent dimensions: it is target-agnostic (a Windows lockfile lists the whole Linux GTK3 stack) and feature-agnostic (it lists every optional dependency, including the ones no enabled feature turns on). The lockfile walk now asks cargo which crates the host build actually resolves (`ace::cargo_resolve::host_resolved_crates`, `cargo tree --offline --locked --prefix none --edges normal,build,dev`) and records the rest as `user_dependencies.platform_active = 0, target_cfg = 'lockfile-only'` (schema 122 adds both columns; the lockfile walk is the only writer). Cached in `kv_store` against the `Cargo.lock` content hash. **`cargo tree`, not `cargo metadata --filter-platform`**: metadata resolves the TARGET axis only. Measured on 4DA's own workspace, host `x86_64-pc-windows-msvc`, 2026-09-08 — Cargo.lock 788 distinct crates, `cargo metadata --filter-platform` 560, `cargo tree` 538; `quinn-proto` is **present** in the metadata answer and absent from the tree, because metadata keeps the `reqwest -> quinn` edge even though `reqwest`'s enabled features contain no `http3`. The MCP server's `activeCratesForHost` had the same gap and is switched to `cargo tree` in the same change, so the app and the MCP resolve one predicate: *a crate that is not resolved for the host is platform-inactive* (documented reciprocally in `platform_filter.rs` and `version-resolver.ts`).
  2. **The one platform filter reads BOTH dependency tables, and says which reason applies.** `platform_filter::load_platform_inactive_packages` was `project_dependencies` only — a table written exclusively by the manifest scan, for `[target.'cfg(...)'.dependencies]` entries, which structurally cannot see a transitive. It now takes `MAX(platform_active) = 0` over the UNION ALL of both tables (falling back to the manifest-only query on a pre-122 database rather than losing the filter), and reports whether the reason is a cfg spec ("other build target" — a target you DO build) or host resolution ("not built here"). Also fixed: `process_cargo_lock` built its direct-dependency set from `dependencies + dev_dependencies` and dropped `target_dependencies`, so every cfg-gated crate the manifest names was classified transitive.
  3. **A project its own repository gitignores is labelled, not suppressed.** The scanner's exclusion tiers are hardcoded name lists with no `.gitignore` awareness. `git check-ignore -q` is consulted per candidate project (`ace::scratch`, memoized per scan) and the verdict stored on `detected_projects.scratch`; the surfaces append "(scratch, gitignored)" beside the dormancy label. Label only — urgency is untouched, because unreachable *findings* are rule 1's job.
  4. **A dormant project is named ONCE, never silenced and never shouted.** The lockfile walk's relevance gate conflated two claims — `compute_project_relevance` is `path_score × recency_score`, so a fresh `examples/` dir and a real repo idle 90+ days both land on 0.1 and both fell below the 0.15 floor. The path half is now separable (`scanner::path_relevance`) and only IT gates the walk: scaffolding is still skipped, dormancy no longer is. Nothing becomes urgent by being indexed (`user_dependencies` carries no relevance; the gated `project_dependencies` reads are unchanged); instead every alert whose affected projects are ALL dormant collapses into one `Urgency::Watch` summary `EvidenceItem` per project (`evidence::collapse_dormant_alerts`, `LensHints::dormant_notice`, applied on all three Preemption feed paths), rendered as a quiet footer row. A dormant project with no vulnerable packages emits nothing.
- **Rationale:** Live 2026-09-07 on the founder instance, all measured. Preemption's #1 item was a HIGH, "version-confirmed" advisory for `quinn-proto` in `D:\4DA` — a crate `cargo tree -e all --target all -i quinn-proto` reports as *nothing to print*, i.e. compiled for no target and no feature on that machine; `anyhow` and `openssl` did the same from the gitignored scratch dir `D:\4DA\victauri-gauntlet`, which was indistinguishable from a product on every surface. Re-measured on 4DA's own lockfile, 250 of 788 crates are unreachable on this host — `quinn`/`quinn-proto`/`openssl`, the entire GTK3 and `objc2` clusters, every wrong-arch `windows_*` shim. In the other direction, `D:\runyourempire\navcal` (dormant since ~2025-11) holds 31 packages with published OSV advisories and 4DA showed **nothing** about it anywhere: the walk skipped its lockfile, so the mirror had nothing to match, and a user who reads Preemption as "my security posture" was told nothing about a repo they still own and may redeploy. The existing dormancy machinery (`cap_dormant_items`, `apply_liveness_policy`) is cap-and-annotate for projects that get IN — it can say nothing about one held out below the floor.
- **Considered:**
  - *`cargo metadata --filter-platform <triple>`, mirroring the MCP as written:* Rejected on measurement — it does not resolve features, so it reports `quinn-proto` as built-on-host and would not have fixed the item that prompted this. The MCP was changed to match the app instead of the reverse.
  - *Deriving the host triple from `ace::platform_cfg::host_target()`:* Not possible — it returns `{os, family, arch}`, never a triple. `cargo tree` needs none: its default target IS the host.
  - *Writing the verdict into `project_dependencies` so the existing filter query works unchanged:* Rejected — that table is the manifest scan's, keyed `UNIQUE(project_path, package_name)` with no ecosystem, and holds no transitives at all; synthesising rows there to carry a lockfile fact would give two writers one table and duplicate the corpus.
  - *Treating an empty cargo answer as "everything is unreachable":* Rejected, and guarded twice (parser and cache) — an empty set would mark the whole lockfile inactive and silently bury every real advisory. Cargo missing, a stale lockfile, a cold `--offline` registry, a held package-cache lock and a timeout all mean *unknown*, and unknown leaves every crate active.
  - *Suppressing or capping findings from a scratch (gitignored) project:* Rejected — a gauntlet is still real code with real dependencies the user may still build. The user needs to be able to TELL, which is a label, not a filter.
  - *Keeping the dormancy floor and surfacing dormant projects somewhere else:* Rejected — a second pipeline for the same data; the floor was one number standing for two different claims, and separating the claims is the root-cause fix.
  - *Leaving `cap_dormant_items`' many-Watch-rows outcome once dormant projects are indexed:* Rejected — 31 rows about a repo nobody is deploying buries the findings that are today's work. One summary per project, with the count and the citations.
- **Open (recorded, not decided):** `knowledge_decay::detect_knowledge_gaps` consults no platform filter at all today (verified: zero `platform_active` / `platform_filter` references), so there is no existing exclusion for lockfile-only crates to join — the dependency-coverage path in Blind Spots inherits the fix automatically through the shared filter, knowledge gaps do not; the scratch label is not yet surfaced in Blind Spots.
- **Follow-up (2026-09-08, activation of #649):** rule 4 shipped only half a pipe, and two separate gates downstream of the walk still swallowed the dormant project. Fixed in the follow-up PR: (a) the MANIFEST scan applied the same conflated floor the lockfile walk had shed, so `navcal` wrote 707 `user_dependencies` rows and ZERO `project_dependencies` rows and had no `detected_projects` row at all — it now persists a dormant project at its real low relevance (`path_relevance` gates it, exactly as the walk does), which also gives `ProjectLiveness` a stored row instead of the filesystem fallback and makes the scratch label reachable; (b) the operative blocker was NOT the relevance floor but `scope_to_active_roots`, which scopes every audited dependency to repos with a commit in the last 60 days — a dormant project fails that by definition. Measured on a founder-DB snapshot: one active root (`D:\4DA`), navcal has zero `git_signals` rows, 707 rows dropped and 3,043 kept. `detected_projects` membership is now a second, dormancy-blind route into the AUDIT scope only (`get_relevant_user_dependencies` stays strictly active-scoped: it answers "what are you working on", not "what do you own"). The 2026-09-04 hole stays shut — a nested foreign checkout is skipped by `repo_identity` in both walks and never becomes a `detected_projects` row. Also corrected: `preemption::load_direct_runtime_deps` feeds the LLM-judged lane, not the OSV lane; its floor was relaxed the same way, with the scaffolding half re-derived from the path in Rust. `get_auditable_scanned_dependencies` KEEPS its `project_relevance >= 0.15` floor — the `user_dependencies` half already carries the dormant project's versions and scope, and the dedup prefers it. And cargo's `.rustc_info.json` write is redirected via `CARGO_TARGET_DIR` to `<data dir>/cargo-resolve-target`: `--locked --offline` does not stop cargo probing rustc BEFORE it reads the lockfile, so even failing runs wrote a `target/` into the scanned tree — live 2026-09-08 17:05 that landed in `src-tauri/fourda-macros/target/`, `tauri dev`'s watcher saw it and restarted the running app mid-scan.
- **Amendment (2026-10-08, audit 2026-10-07 wave 4F; `PIPELINE_VERSION` 39 → 40):** rules 3 and 4 stand for what is *shown* — a scratch or dormant project stays detected, listed, labelled ("dormant N d" / "scratch" in Settings → Your Stack, "(scratch, gitignored)" on findings), and its advisories still reach Preemption's "Dormant projects" footer through the dormancy-blind audit inventory. What changes is what such a project may *ground*: it no longer feeds Signal relevance, "Affects You", the "What you would have missed" hero, or the critical banner. One rule decides, per PROJECT, not per repository root: `project_inclusion::counts_toward_stack` — not hard- or user-excluded, and neither dormant (>90 days on the project's own evidence, `ace::dormancy`) nor scratch (`detected_projects.scratch`, the `git check-ignore` verdict) unless the user force-includes it (a `!path` entry in the existing `excluded_project_paths` setting — no new storage). Applied in `temporal::get_all_dependencies` (the grounding set; the inventory readers — the `user_dependencies` writer, OSV version queries, the release/CVE ecosystem probe — read `get_inventory_dependencies`, unchanged), in `get_relevant_user_dependencies` (the legacy notification path), and in Settings' "N of M projects counted" (which now reads the same verdict). An advisory whose every affected project fails the rule is scored `applicability = "affected_inactive"`: not a critical alert, not a dependency event, not strongly grounded, its Signal tier capped at Advisory; the item and its score are otherwise unchanged. Configured context folders that do not exist on this machine are listed as "not on this machine". **Rationale:** live 2026-10-07, Signal's hero and Key Signals' "Affects You" led with "[RUSTSEC-2026-0190] anyhow … Security issue affects anyhow in 4da/victauri-gauntlet" — `D:\4DA\victauri-gauntlet` is git-ignored and untracked inside the 4DA repository, dormant 161 days, and Preemption itself listed it under "Dormant projects", while every live project already ran anyhow ≥ 1.0.103 (the fix). Three readers answered "is this the user's stack?" three ways: grounding asked whether the enclosing REPOSITORY root had a commit in 60 days (so a nested folder inherited `D:\4DA`'s heartbeat), Settings asked only about exclusions (it counted `victauri-gauntlet`, the scratch `d:/4da/cli` and `fourda-infer-proto`, 119 days idle), and the matcher deliberately asked nothing. A label the hero ignores is not a label. **Considered:** *dropping inactive projects from the audit inventory too* — rejected, it is rule 4's silenced-dormant-project failure again (navcal); *capping urgency only, keeping the "Affects You" claim* — rejected, the claim itself was false; *a new "force include" settings field* — rejected in favour of gitignore-style negation in the one existing list, which every reader already funnels through `project_inclusion::user_excluded_paths`.
- **Date:** 2026-09-08
- **Status:** Final

---

### AD-044: An Aggregate Row Is True for Every Member It Names

- **Decision:** 2026-09-09, adversarial audit #2 closing fix (display classification only — no schema change, no `PIPELINE_VERSION` bump; nothing is scored differently, only what is asserted about the scores). Two rules:
  1. **The upgrade plan groups a package by EXPOSURE, not by name.** `evidence::upgrade_plan::aggregate_by_package` folded every advisory for a `(ecosystem, package)` into one row, graded it by the most urgent, and named the union of their projects. A package is installed at whatever version each project pinned, so an advisory applies per PROJECT — and the matcher already computes that attribution (`MatchedAdvisory::project_paths`, `dependency_instances`). Projects carrying the identical advisory set now share a row; a project with a different set gets its own (`split_by_applicable_advisories`), and every instance-derived judgement (dev-only, transitive-only, fixable-now) is scoped to the projects the row names. One cohort — one version, or several the same advisories cover — is the previous behavior and keeps the previous item id; a package that splits gets a `:<lowest-advisory-id>` suffix so triage on one exposure cannot silence the other.
  2. **A version slot holds a version or nothing.** The OSV alert's title and explanation were always `"{pkg}@{version_str}"`, and `version_str` for several installed versions was the prose `"{count} affected installed versions"` — so the alert read *"vitest@2 affected installed versions: 2 known vulnerabilities"*. That string is the measured mechanism of the harmful brief advice: the model read the `vitest@2` out of it. `alert_subject` now emits `pkg@<a real version>` or a form carrying no `@` at all (`"vitest (across 2 installed versions)"`).
  3. **A coverage gap whose every signal was disqualified is not a gap.** Blind Spots' `uncovered_dep_to_evidence_item` fell back to the raw `available_signal_count` when the breakdown came back all-zero. Such deps are now dropped before recommendations, the score and the counts (`is_still_a_coverage_gap`); a dep with NO signals is a different, real gap ("unmonitored") and is always kept.
- **Rationale:** Live 2026-09-09 on the founder instance, all measured against OSV. The Preemption tab's #1 row read "Upgrade vitest to >= 4.1.11 — clears 2 advisories across 2 projects", **critical**, naming `c:/users/administrator/documents/navcal` and `d:/4da`. `dependency_instances`: navcal 3.2.4, D:DA 3.2.6, mcp-4da-server 4.1.11. GHSA-5xrq-8626-4rwp (CVSS 9.8) is fixed at `3.2.6` and `4.1.0`; `POST /v1/query` for `vitest@3.2.6` returns GHSA-82fw-gwwq-j7x9 alone. D:DA was never exposed to the critical, and its severity was the row's. Three harms followed from the one aggregation: the row was wrong for the project the reader actually works in; the 12:01 AI brief amplified it to "vitest in d:/4da has 2 known vulnerabilities at CRITICAL severity … bump to a clean version of `vitest@2` or above" — 2.x is affected by BOTH advisories, so the product advised a downgrade into the vulnerability; and because AD-043's collapse folds a row only when EVERY project it names is dormant, a project idle 295 days put a Critical at the top of a live feed. Separately, `sha2 (crates.io) — 2 updates to review` and `ed25519-dalek — 2 updates to review` were rows whose only signals were registry releases of versions already installed — the 2026-09-07 narrowing counts them in no bucket, and the item then reported them anyway.
- **Considered:**
  - *Keeping one row and naming the attribution in the explanation ("the critical affects navcal only"):* Rejected — the row still SHOWS Critical, the tab ranks by urgency, and the AI brief reads `urgency` + `affected_projects`, not prose. The wrong severity would keep leading the feed and keep reaching the brief.
  - *Grading the row by the LEAST urgent advisory that applies everywhere:* Rejected — it under-reports the project that genuinely is exposed, which is the worse direction for a security surface.
  - *Splitting one row per project:* Rejected — a package at one version across five projects is one situation and one action; five rows is the noise the original aggregation correctly removed. The split is by advisory SET, so it fires only where a single row would lie.
  - *Treating the brief's `vitest@2` advice as an LLM hallucination to fix in the prompt:* Rejected on measurement — the string the model read was `"vitest@2 affected installed versions"`, produced by the alert itself. A prompt rule would have papered over a data defect that every non-LLM reader also sees.
  - *Retitling the disqualified Blind Spots rows ("nothing new since your version") instead of dropping them:* Rejected under doctrine rule 3 — the row would inform no action, and the count it feeds ("N needs attention") would still be wrong.
  - *Filtering the disqualified deps in `blind_spot_report_to_feed` only:* Rejected — `report.uncovered_dependencies` also feeds `uncovered_count`, the score and the recommendations, so a feed-only filter would have reproduced the surfaces-disagree-on-counts family the audit was opened to close.
- **Date:** 2026-09-09
- **Status:** Final

---

### AD-045: A Package Is (Ecosystem, Name); An Advisory Is Judged Against the Install It Names; Every Process That Opens the Database Has a Voice; A Prompt Carries Labels, Not Paths

- **Decision:** 2026-09-10, follow-through on the "4DA Under Oath" adversarial audit. No schema change and no `PIPELINE_VERSION` bump: no evidence score changes, only what is asserted about scores, installs and storage. Five rules:
  1. **A dependency is (ecosystem, name).** Every per-package lookup that feeds a claim is keyed by the canonical ecosystem (`osv::exposure::canonical`, over `Ecosystem::parse` — the tables store three vocabularies: `rust`/`javascript`, `crates.io`/`npm`, and the linker's placeholder `advisory`) as well as the name. Blind Spots' coverage map, installed-version lookup and signal breakdown were keyed by name; knowledge gaps' `still_vulnerable`, `advisory_tier_for` and `affected_project_paths` queried `osv_advisories` by name. A registry row now speaks only for its registry's ecosystem, an advisory row only for its advisory's.
  2. **AD-044 binds every materializer, not the two where its symptom was seen.** Blind Spots' "you're on X – Y" span is scoped to the projects the row names as well as to its ecosystem.
  3. **An advisory row is judged LIVE against the installs a claim names.** `osv::exposure::advisory_row_reaches` resolves an osv/cve source row to its stored advisories (an osv row's `source_id` is the advisory id; a cve row's CVE id is resolved through the mirror's `aliases`) and checks each install against its own ecosystem's range. The scoring-time verdict stored in the breakdown (`is_version_affected`) is consulted only when the mirror cannot resolve the row.
  4. **Every process that opens the database has a voice, and destructive windows are clamped where they are read.** The headless engine persists its recovery notice as `data/.db-recovered` (`db_recovery_marker`); the app's startup health reports it once; the MCP server's `data_freshness` surfaces it (sibling MCP PR). Retention is clamped to 7..=365 days in `MonitoringConfig::retention_days` — the one reader every prune uses — and in `Settings::validate`; `run_maintenance` shares `cleanup_old_items`' day boundary.
  5. **A prompt carries labels, not paths.** Every `LLMClient` entry point passes `privacy_egress::scrub_prompt`, which rewrites the user's home directory, configured context directories and detected project roots to short labels; a unit test fails if an entry point dispatches to a provider without it. Builders use `privacy_egress::project_label`, which never yields the home directory's name or a drive letter.
  Also in this change: the ranked read has a terminal tie-break (`RANKED_ORDER_EXPR` ends `id DESC`), and `docs/API_REFERENCE.md` no longer documents two commands that never existed.
- **Rationale:** Live 2026-09-10 on the founder instance, all measured. (a) `get_blind_spots` returned `bs_uncov_crates.io_jsonwebtoken (crates.io)` naming `d:/4da/relay` (9.3.1) and `d:/4da/src-tauri` (10.4.0) with "you're on 9.0.3 – 10.4.0" — 9.0.3 is the npm `jsonwebtoken` in `d:/4da/editors/vscode/4da` — and the name-keyed `dep_lookup` meant the npm dependency had no row at all. (b) `get_knowledge_gaps`, which renders on the Blind Spots tab, said "hono v4.13.5: 3 unread security advisories" for GHSA-crvj-82cr-hjcx / GHSA-g6gw-c38x-mqfc / GHSA-gqvv-2mrq-wpjv (CVE-2026-84363/-84364/-84365), all fixed IN 4.13.5: the rows were scored while 4.13.3 was installed and the gap's filter trusted that stored verdict (its severity path re-checked — Medium, not High — its count and its "Review advisories" action did not). (c) `db/history.rs::run_maintenance` compared `last_seen < datetime('now', '-N days')`; its sibling `cleanup_old_items` already used `date()` with a comment naming the hazard; `Settings::validate` did not clamp `cleanup_max_age_days` — only the `set_cleanup_retention` command did — so a hand-edited 0 reached the daily job. Note `date()` alone does not make 0 safe (it still deletes everything not re-seen today): the clamp is the fix, the boundary makes the two primitives agree. (d) `take_db_recovery_notice` had exactly one caller, `startup_health::check_database` — the GUI; the scheduled refresh runs `run_headless` in its own process, so a restore or quarantine there reached nobody. (e) All 10 stored briefs contained `d:/4da/...` paths, because `digest_commands/grounding.rs` built " -- affects: <absolute path>"; `user_dependencies` holds `c:/users/<name>/documents/navcal`, one advisory away from sending the OS username; `check-privacy-egress.cjs` guards raw-content columns and a path is not one. (f) 100 of 651 surfaced items sat at exactly 0.5000 and `RANKED_ORDER_EXPR` had no terminal key.
- **Considered:**
  - *Scoping only the version span and keeping name keys:* Rejected — the npm row would still vanish and the security count would still cross ecosystems.
  - *Re-scoring items when an install changes, so the stored verdict stays current:* Rejected — a rescore per `pnpm install` is the wrong cost; the live check at read time is exact and touches only the handful of linked advisory rows per dependency.
  - *Crediting an unresolvable advisory row to no ecosystem:* Rejected — an advisory the mirror has not synced yet would silently vanish; unresolvable rows keep the conservative pre-AD-045 behaviour.
  - *Fixing path egress builder by builder only:* Rejected — the next builder will not know. The scrubber at the four entry points covers future builders by construction, and the guard test makes skipping it a build failure.
  - *Scrubbing every path-shaped string:* Rejected — it would rewrite article text (`C:\\Windows\\System32`). Only the user's own roots are rewritten.
  - *Making `run_maintenance(0)` itself refuse:* Rejected — it is the storage primitive tests drive with small windows; the policy lives in `retention_days()`, clamped at every read.
- **Open (recorded, not decided):** two name-keyed lookups remain, both measured and both outside this change's surfaces. (1) `scoring::pipeline_v2::installed_versions_for_dep` resolves "already installed" from `user_dependencies` by name, scoped only by the dependency's project paths. It is a scoring input, so fixing it needs a `PIPELINE_VERSION` bump and a drain. (2) `platform_filter::load_platform_inactive_packages` groups by name, so a name inactive in one ecosystem and active in the other counts as active. Live 2026-09-10, six names span both ecosystems with an inactive copy (`errno`, `is-docker`, `is-wsl`, `jsonwebtoken`, `semver`, `unicode-properties`). The error runs in the conservative direction (a finding stays visible that could be de-prioritised); its callers (Preemption, the upgrade plan) are being changed in a sibling PR, so it follows that one.
- **Date:** 2026-09-10
- **Status:** Final

---

### AD-046: Pinned Is Not Installed; Exposure Discounts Compose and Live in One Function

- **Decision:** 2026-09-10, trust-audit fix arc, Lane C (no schema change, no `PIPELINE_VERSION` bump — nothing is scored differently; what 4DA asserts about installs changes). Three rules:
  1. **Dev scope is read from the lockfile graph, and unknown is never dev.** For pnpm, runtime roots are an importer's `dependencies` + `optionalDependencies` and dev roots its `devDependencies`, every importer counted (the walk attributes a workspace's whole lockfile to its directory); reachability follows EVERY child edge of a reached package (a runtime package's own optional dependencies ship with it); a package is dev-only iff a dev root reaches it and no runtime root does (`ace::dep_scope`). `package-lock.json` supplies npm's own `"dev": true` (`devOptional` is not dev-only). The npm processors (`ace_commands/dependencies_npm.rs`) write the verdict to `dependency_instances.is_dev`/`scope` AND `user_dependencies.is_dev`; a transitive row's `is_dev` follows the latest lockfile verdict (the old `MIN(existing, new)` could only ever clear it), a direct row keeps the manifest's. The edge parser reads v9 `snapshots:` — where pnpm 9 moved every dependency map — as well as v5/v6 `packages:`, strips peer suffixes from identities, and no longer turns a scalar field after a child map into an edge.
  2. **Exposure discounts compose, in ONE function.** `osv::identity::scope_adjusted_urgency(base, all_transitive, all_dev)`: a transitive-only install clamps Critical to High (AD-040), then a dev-only install drops one level (Critical → High, High → Medium, Medium → Watch). Its inputs come from `ExposureScope::of` — the version-confirmed installs in the projects the row names (AD-044) — and BOTH aggregators call it: `preemption::osv_alert_urgency` (the free floor, and through `get_preemption_feed` the brief) and `evidence::upgrade_plan::package_group`. A parity test drives both call paths over every tier × transitive × dev combination. The MCP server's TypeScript twin carries the same name.
  3. **Pinned is not installed.** `evidence::install_drift` reads, live, what `node_modules` holds for each active project's direct npm dependencies — Node's lookup: the project, then its parents up to the repository root, at most six levels — and emits ONE Preemption row per project whose install disagrees with its lockfile, naming the one command that fixes it (`pnpm install` / `npm ci` / `yarn install`, by the lockfile whose pins were stored). High when that command clears an npm advisory the running copy has ("the fix is merged but not running"), Medium when the running copy and the pin are both exposed, Watch otherwise. Exposure is ecosystem-scoped (npm advisories only, never a same-named crate's). Never installed is not drift; an optional dependency that did not install is not drift; an unreadable manifest is skipped. The row is identified by its `install-drift:` id (`evidence::install_drift::ID_PREFIX`), is never regrouped under an Upgrade Plan step, and its projection reaches the brief (via `get_preemption_feed`) only when the fix it would print is true.
- **Rationale:** Measured on the founder instance 2026-09-10 (schema 122, `PIPELINE_VERSION` 35). (1) Preemption / Upgrade Plan #1 was `sandbox` HIGH ("No fix published for sandbox — 1 advisory across 1 project", `d:/4da/paddle-webhook`), above `jsonwebtoken` MEDIUM (`d:/4da/relay` 9.3.1, crates.io GHSA-h395-gr6q-cpjc, a live auth bypass fixable now with a one-line bump to 10.3.0). paddle-webhook's `package.json` has no `dependencies` field — only `devDependencies` (vercel, typescript, @types/node) — and `sandbox@3.1.2` reaches it only as `vercel` → `sandbox` → `@vercel/sandbox`. Its lockfile is pnpm v9, whose edges live under `snapshots:`; `parse_pnpm_lock_edges` read `packages:` and stopped at the next top-level key, so it found zero edges. And the walk wrote `is_dev = 0` regardless: all 8,346 `dependency_instances` rows read `is_dev = 0, scope = 'unknown'`, and its `store_dependency(.., false, ..)` overwrote the manifest's dev flag on direct devDependencies too (paddle-webhook's `vercel`, `typescript`, `@types/node`: `is_dev = 0`) — so no dev-only discount could fire anywhere. (2) `preemption::rank_osv_urgency` dropped a dev-only Critical or High to Medium; `upgrade_plan` dropped a dev-only row one level. A dev-only direct Critical read Medium in the brief and High on the tab, although AD-040's comment said the two applied "the SAME scope discounts"; they also read different instance sets (the plan counted unconfirmed installs). Fixing (1) alone would have made `sandbox` Medium in the brief and High on the tab. (3) `mcp-4da-server/pnpm-lock.yaml` pinned hono 4.13.5 from 2026-09-09 21:43Z while `mcp-4da-server/node_modules/hono/package.json` stayed at 4.13.1 for 25 days (CVE-2026-84363/-84364/-84365), because activation ran `pnpm install` at the repository root only. `dependency_instances.version` said 4.13.5, so Preemption, Blind Spots, the brief and the MCP all reported the fix as done while the code that loads was vulnerable.
- **Considered:**
  - *Persisting `installed_version` in a schema-123 column:* Rejected — a live read is always current (the row clears the moment the command has run), and a migration adds the rebuild-both-binaries activation hazard this repo has already lost a corpus to (2026-08-16).
  - *One install-drift row per package:* Rejected — the action is per project; one install command fixes every drifted package, and N rows for one command is noise.
  - *Treating unknown dev scope as dev:* Rejected — it understates risk on a security surface. A lockfile the parser cannot read, or a package reachable from neither root, stays runtime.
  - *Keeping two rule implementations "in sync by comment":* Rejected — they had already drifted, under a comment saying they matched.
  - *Heuristic provenance for every drift row:* Rejected for the rows whose urgency rests on an OSV range match. Heuristic provenance is capped below High by `cap_unverified_item_urgency` and `apply_liveness_policy`, and the brief admits only verified alerts — so the brief would have said Medium (or nothing) where the tab said High: one fact, two severities, the defect this decision exists to end. Exposure rows are `osv_verified` (an OSV range match against a version read straight off disk); Watch rows stay `heuristic`.
  - *Grading a mixed cohort per install and keeping the most urgent:* Rejected — the rule keeps one input shape, shared with the MCP twin. A mixed cohort (a transitive runtime install beside a direct dev one) grades as a cohort, which can only overstate, never understate.
  - *Following Node's lookup past the repository root:* Rejected — a stray `node_modules` above the repository is not the project's install; the row says exactly where it looked.
- **Open (recorded, not decided):** Rust has the same direct-dev overwrite (`process_cargo_lock` passes `is_dev = false`), but `Cargo.lock` carries no dev edges, so a dev-dependency cannot be proven dev-only without cargo's resolution — it stays `unknown`. `yarn.lock` gets no dev scope. `instances_from_packages` marks every version of a direct dependency's NAME as direct, so a transitive copy of a direct package can read "fixable now". An advisory with neither a CVSS score nor a curated label still grades by summary keywords on the alert path and Medium on the plan — a base-tier divergence outside this decision's scope rule. The Preemption view renders drift rows in its existing sections (verified or developing); a dedicated badge is not built. A structured `LensHints::install_drift` field was specified and NOT added: every new `LensHints` (or `EvidenceItem`) field must be listed in the exhaustive literal in `knowledge_decay.rs`, which a peer PR held while this landed — the follow-up adds the field there (better: make that literal spread `..LensHints::default()` so a new hint never touches it again).
- **Date:** 2026-09-10
- **Status:** Final

### AD-048: A Local Model Judges Only After It Passes Both Bars; No LLM Verdict Removes a Release of the User's Own Dependency

*(Numbered 048: AD-047 is reserved by the pending project-liveness proposal.)*

- **Decision:** 2026-09-25 (no schema change, no `PIPELINE_VERSION` bump — `score_item` is untouched; verdict lanes and the Ollama request change). Three rules:
  1. **Every 4DA request to Ollama disables hidden reasoning and pins its context.** `llm::ollama_chat_body` sends `think: false` and `options.num_ctx = 8192` on every `/api/chat` call (completion, structured, streaming); the model warm-up and the Settings connection test send `think: false`. Models that cannot think accept `false`; only `true` errors.
  2. **A local model is a feed judge only after it passes both bars:** at or above fresh Haiku 4.5 on real blind items, one item per call, production item format; AND the `bench:judge` MCC floor (0.55) run through the production code path (`judge_items_per_call` now sizes the benchmark's requests exactly as the lane does). The allowlist is `llm_judgments::MEASURED_LOCAL_JUDGES` = gemma4:26b, gemma4:12b, qwen3:14b.
  3. **No LLM verdict removes a registry release of a matched dependency** (`db::llm_judgments::dependency_release_sql`: `content_type = 'release_notes'`, a source in `dep_linker::REGISTRY_SOURCE_TYPES`, a non-empty `matched_deps`). The ingest gate excludes such rows in its candidate query; the verdict drain lets a reject stand only where the pipeline itself proposed the demotion (a pending promotion stands, a corrupt marker escalates); and the verdict cycle withdraws any `llm_reject` already written on one (cleared, never flipped — the risen sweep re-verdicts it by score). Editorial rows that merely name a dependency, and model cards name-matched to one, stay demotable.
- **Rationale:** Measured 2026-09-24/25 (Ollama 0.34.4, RTX 4080 16 GB; evidence `.claude/plans/laya-own-model-2026-09-24/`). (1) Through 4DA's own request shape gemma4 reasoned silently on every item — ~2,000 tokens, 29 s/item (26b) and 11–22 s/item (12b) against 2.4 / 1.8 s with thinking off — and dropped verdicts; the Settings test (`num_predict: 10`) got empty content and would tell the user the model was corrupted. Ollama's default context is 4,096 tokens while the Brief prompt averages ~5,300. (2) On 400 blind real items gemma4:26b scored AUC 0.930 against fresh Haiku 0.883 (+0.046 [+0.016, +0.081]); gemma4:12b 0.906; qwen3:14b 0.893. Through the production path: MCC 0.750 / 0.652 / 0.597. qwen2.5:14b — allowlisted by #708 on a 0.964 measured with `(id=0)` item headers; 0.913 with real ids — scored MCC 0.497 / 0.556 / 0.529 with 10–11 false demotions of 49 relevant, and was removed. After the fix, engine cycles on a live-corpus snapshot averaged 120–126 output tokens per ingest call. (3) Live, 22 registry releases of real dependencies (rusqlite, sha2, better-sqlite3, ed25519-dalek, sqlite-vec, …) sat demoted `llm_reject` by Haiku — 9 by the ingest gate, 5 by the drain, 8 by both — because the ingest profile lists ten tech names and no dependencies while the prompt says to reject what cannot be confirmed in the stack; gemma4:26b demoted `jsonwebtoken v11.1.0` (a direct dependency) on its first cycle. With the guard, the same cycle withdrew all 22 (none carried `llm_reject` afterwards), and all 8 dependency releases re-judged by gemma4:26b that cycle stayed curated.
- **Considered:**
  - *Giving the ingest judge the dependency list instead:* Not chosen as the fix — the rich (rerank-lane) context moved AUC +0.009 for gemma4:12b and −0.029 for gemma4:26b on the blind set, and a context change re-measures every provider. A deterministic dependency fact should not depend on a model reading a list correctly.
  - *Filtering exempt rows after the candidate query:* Rejected — immune rows would hold the LIMIT slots on every pass and starve legitimate demotions.
  - *Escalating the drain's reject on a pending promotion:* Rejected — an exhausted marker resolves to a rejection, so it would only delay the loss by seven days.
  - *Temperature 0 on every Ollama call:* Rejected — the same body carries long Brief generations, where greedy decoding invites repetition loops in small models; the judge's temperature sensitivity was not measured on Ollama.
  - *Raising `MIN_OLLAMA_VERSION`:* Not needed — older servers ignore the unknown `think` field and qwen3's `/no_think` prefix stays. gemma4 was verified on 0.34.3/0.34.4; the 0.9.0 it replaced predates Gemma 4 (inferred unable to load it, not tested).
- **Open (recorded, not decided):** onboarding still auto-pulls `llama3.2` (which cannot judge) for new Ollama users; it now prefers an installed measured judge (`pickOllamaModel`), but choosing a default download by detected VRAM is a product decision (7.6–18 GB vs 2 GB). The rerank lane's tier table (`llm_capability::KNOWN_TIERS`) was not changed — gemma4/qwen3 still rerank as Basic (skipped), unmeasured for that lane.
- **Date:** 2026-09-25
- **Status:** Final

---

### AD-049: The Upgrade Plan Carries a Machine-Readable Work Order

- **Decision:** 2026-10-02, dependency-handoff Phase 3b (no database migration, no `PIPELINE_VERSION` bump; the persisted plan envelope moves from schema 3 to 4). Four rules:
  1. **The work order lives in the persisted snapshot envelope, not in `EvidenceItem`.** `UpgradePlanSnapshot` (kv_store `upgrade_plan_snapshot`, what `4da plan --json` prints verbatim) gains `steps: Vec<UpgradeStep>` (`evidence::upgrade_steps`). A step is a handoff record for a coding agent, keyed by the `id` of the item it belongs to: `ecosystem` (OSV-canonical), `package`, `lines` (`installed`, `target` — the minimum clean version for that line from `osv::fix_target` —, `upgrade_type` `patch`/`minor`/`major`, `clears_all_known`, and `sites` of `{project, direct, dev}`), `mechanism` (`manifest_bump` when every site declares the package, `lockfile_or_parent_update` when no site does, `mixed` otherwise, `no_fix` when no line has a target), every `advisory_ids` (aliases included) and a fixed `verification` sentence (re-run `4da plan --json` after 4DA recomputes; the step must be gone). `EvidenceItem` is unchanged, no UI renders a step, and it is not a new intelligence type in the rule-1 sense: it carries no fact the item does not already state, only the same facts as fields.
  2. **One computation, two renderings.** `upgrade_plan::build_upgrade_plan` builds each step from the same `PackageGroup` — the same `LineTarget`s — it builds the item's title from, in the same pass; a step is dropped with its item when the item fails validation; `persist_upgrade_plan` never writes a step whose item is not in the envelope. A parity test asserts every step names an item, every item has its step, and every step's targets are exactly the ones its title shows. The one maintenance-notice item (`upgrade-plan:informational`) carries one `no_fix` step per package it names, so `(item_id, ecosystem, package)` — not `item_id` alone — is the unique key.
  3. **The reader stays fail-closed.** Any `schema_version` other than the current one reads as absent (`read_upgrade_plan_snapshot`, the MCP reader), so the caller recomputes or falls back; a v3 snapshot is never read as a v4 one with an empty work order.
  4. **The MCP `upgrade_planner` reads the app's plan when there is one.** When the app database holds a current-schema snapshot, the tool returns its `steps` with `generated_at`, `expires_at` and `provenance: "app_plan"`, and flags it `stale` past `expires_at` instead of hiding it; only when there is no usable snapshot does it run its standalone heuristic, labelled `standalone_heuristic` as before. No matching is reimplemented in TypeScript.
- **Rationale:** The persisted plan was written for a person. An agent that pulled it found the target version only inside title text ("Upgrade undici to >= 6.28.1 (major) — clears 3 advisories across 1 project") and had to parse prose for the ecosystem, the installed version in each project, whether the jump is a major, and — the largest gap — whether the fix is a manifest bump at all: 42 of the 50 live plan items on 2026-10-01 were transitive-only, where the right move is a parent update or lockfile refresh, and an agent that "bumps" a package it does not declare adds a new direct dependency instead of fixing the old one. Separately, the MCP `upgrade_planner` never read the app's plan; it recomputed its own name-and-lockfile heuristic, so an agent could be told a different target than the app shows for the same install (the machine-wide-maximum defect #781 fixed in the app does not exist in a plan the tool never reads).
- **Considered:**
  - *Structured fields on `EvidenceItem` (or a typed `LensHints::upgrade_plan` payload):* Rejected — every intelligence surface carries `EvidenceItem`, so a plan-only field is optional noise on all of them, every new field must be added to the exhaustive literals other materializers build (the AD-046 follow-up hazard), and it is regenerated into frontend bindings no screen reads. The envelope is already the DB-as-interface artifact out-of-process readers consume.
  - *A separate table (`upgrade_steps`):* Rejected — a migration brings the rebuild-both-binaries activation hazard this repo has lost a corpus to (2026-08-16), and two writes can disagree; one JSON envelope is written atomically with the items it describes, and its freshness metadata already covers both.
  - *The MCP recomputing the plan in TypeScript:* Rejected — it is the defect being fixed. A second implementation of range matching, per-line clean-version walks, exposure splitting and scope discounts drifts from the first (it already had: name-keyed CVEs, AD-046's twin rule); one brain, read by both.
  - *Keeping `item_id` unique by giving each maintenance-notice package its own item:* Rejected — the 2026-09-06 audit folded those fourteen nothing-to-upgrade rows into one Watch item on purpose; the work order follows the plan's shape, not the reverse.
- **Date:** 2026-10-02
- **Status:** Final
- **Amended 2026-11-10 (Y5, schema v5):** `mechanism` gains `lockfile_refresh` (every transitive copy's requirement admits the fix), `parent_update` (a parent must move, and the registry or a project on this machine shows a release that admits the fix) and `blocked_upstream` (no published release of the parent, or of the declared dependency it arrives through, newest included, admits the fix); `lockfile_or_parent_update` narrows to "some route undecided, or the copies' routes differ". A step may carry `blocked_upstream` holds (`project`, `installed`, `cleared_version`, `parent`, `parent_version`, `requirement`, `held_by`, `held_by_newest`, `options`). Field meaning changed, so `PLAN_SCHEMA_VERSION` is 5 and a v4 reader (MCP <= 6.2.7, `APP_PLAN_SCHEMA_VERSION = 4`) fails closed with its stated reason until it learns v5. The decision is `evidence::upgrade_blocked`, read from the route data the plan already loads; no new type on `EvidenceItem`.
- **Amended 2026-11-23 (rule 1's `manifest_bump`; no schema change):** `lockfile_refresh` means "no manifest change" for every copy, not only transitive ones. A row whose declared ranges all already admit the fix (`osv::direct_upgrade::all_refresh`, the reading the item's own text used: navcal's `"next": "^16.4.3"` said `npm update next` in the text and `manifest_bump` in the step) is `lockfile_refresh`, and `manifest_bump` keeps "every site declares it and some range does not admit the fix, or could not be read". A transitive copy whose parent must move is a refresh too when every declared dependency the parent arrives through already admits a fixed parent release as installed (`upgrade_blocked::route_refreshes`; the lever's named release is then its installed version): navcal's glob through sucrase under tailwindcss 3.4.18 (`^3.35.0`), victauri's @azure/msal-node through @azure/identity under @vscode/vsce 3.9.1 (`^4.1.0`). Both are values a v5 reader already handles with the same action, so the schema stays 5. The plan's `expires_at` is never later than `source_freshness` plus the sync horizon, and `source_freshness` is the readiness floor of the ecosystems the inventory needs (`plan_snapshot::advisory_horizon`).
- **Amended 2026-11-23 (rule 4 superseded for one project; founder-approved, Decision 24):** `@4da/mcp-server` 6.5.0 computes one project's plan from that project's lockfiles in every mode (`provenance.mode: "lockfile_engine"`) and no longer returns the app's stored plan for it. The adversarial audit of 6.4.0 measured why rule 4 failed in practice: the stored plan was returned unchecked (a 0-step plan beside a lockfile that had since pinned a critical `minimist`; `stale: false` on 40-day-old advisory data), it carried no parent and no command where the server's own engine named both, on four fix-route disagreements the server's engine was right and the plan wrong, and users run the app and the server at independent versions (released v1.0.3 against a newer server), so "one brain" was in practice an older brain. The drift rule 4 guarded against is now held by the shared conformance corpus (`src-tauri/tests/conformance`, which both engines score against, pinned in the server's `conformance.lock`) instead of by one engine reading the other's output. What remains of rule 4: with the app's database attached the server's answer carries `app_plan_check` (`agrees`, `differs` with up to ten differences, `not_comparable`, `no_plan`), so a different target than the app shows is stated, never silent; and for the all-projects scope (`project_path: "*"`, which the Brief hand-off uses and only the app's plan covers) the server still returns the stored plan, labelled `app_plan` and unverified, and marks it stale when it is past `expires_at`, built on advisory data older than 24 hours, or older than a covered lockfile. Rules 1 to 3 stand.

---

### AD-050: The Brief Is Written From Computed Facts; It Is Shown, Once a Day, and Says Only What Changed

*(Numbered 050: AD-049 is referenced by the dependency-handoff work order, #781.)*

- **Decision:** 2026-10-02, PENDING-DECISION Decision 2 (approved by the operator). No schema change, no `PIPELINE_VERSION` bump.
  1. **Facts first.** `brief_facts` computes everything the brief may claim, and the model only explains it:
     - **security:** the Preemption feed's version-confirmed alerts. The fix path is worked out from `dependency_edges`: bump a direct dependency; refresh the lockfile when the parent's requirement (npm) or semver compatibility (Cargo) admits the fix; otherwise upgrade the named direct parent. The worst advisory tier is stated, and dev-only, scratch and dormant projects are labelled;
     - **upgrades:** breaking or yanked releases of DIRECT dependencies published in the last 30 days (`release_grade`), the latest version per package, never the user's own packages (detected project names), never a version already installed;
     - **worth knowing:** feed items published in the last 7 days that the judge approved (≥ 0.5), never featured on an earlier day, with a 600-character body excerpt under the `titles_only` gate.

     The same facts render as the deterministic floor. `briefing_groundedness::check_factual_claims` checks every narrated upgrade target against them: one retry, then the floor.
  2. **Shown.** The written brief is the Brief tab's hero (`NarratedBrief`). The tab no longer promotes items by keyword `signal_priority`.
  3. **Once a day, plus when the facts change.** App-initiated triggers pass `auto: true`. The backend reuses today's (local) brief while the facts fingerprint is unchanged. An explicit Regenerate always writes a new brief.
     *Amended 2026-10-07 (audit: 4 auto briefs on local 2026-10-06):* an upgrade fact's identity, in both the fingerprint and novelty, is its release line (major at ≥1.0, `0.minor` below) plus the yanked flag, so a patch inside a reported line is not news. A below-HIGH advisory's identity is its package key and sorted advisory ids, never its fix path. After 3 briefs in the local day, auto triggers reuse the latest brief unless a NEW HIGH/CRITICAL advisory appears (`brief_cadence`). "Dev tooling" is a fact: a narrated line that tags a runtime package loses the tag (`briefing_dev_tags`).
  4. **Only what changed.** A per-fact novelty record in `kv_store` dates each fact's first report. Unchanged facts fold into one "Still open" line. Seal replay (yesterday's brief fed back as context) is retired: it was the brief's only continuity input, its weekly/monthly rollups were never called, and it re-asserted stale claims (AD-044 era).
- **Rationale:** live audit 2026-10-01, measured against the DB, lockfiles and OSV:
  - 168 briefs in 6 days (~28/day), because no frontend caller passed `auto`; 73% of topics repeated the previous brief.
  - The narrated text was rendered nowhere on the tab.
  - The model wrote from titles only, under a prompt that asked for "concrete details from the articles".
  - "rmcp: a lockfile refresh should resolve it" appeared in 10 of 10 briefs, but victauri-plugin 0.8.4 pins rmcp 1.x.
  - fastembed 5.17.4 → 7.1.0 was never mentioned, while axum 0.8.9 (April, installed) and TypeScript 6.0 (March) were reported as news.
  - The operator's own victauri 0.9.0 was presented as news, and openai/stripe were dismissed as "not in your project" although navcal declares both.
  - The tab's "Critical: hono" card was false: 4.13.8 is installed, the fix is 4.13.7, the advisory is MEDIUM, and hono is never imported.
  - The morning notification brief's lexical gate rejected 82 of 115 syntheses because the model named the user's own stack ("Rust/Tauri/Axum") or the prompt's own label ("Standing"). Its dependency context was the first 50 of 144 deps alphabetically, and its #1 item was a 2024 blog post.
- **Considered:**
  - *Keep title-only prompts and harden the system prompt:* Rejected. Prompt rules have repeatedly failed against facts asserted in the input (brief-grounding, 2026-06-06); compute the fact instead.
  - *A new backend command serving the facts as bespoke JSON to the tab:* Rejected. Doctrine rule 4 forbids it, and the narrated brief and the floor already carry the facts. Per-item cards stay on Preemption, which owns the EvidenceItems.
  - *Fixing `pipeline_v2`'s ungraded-advisory "Critical" default in this change:* Deferred to the Signal/scoring lane. It needs a `PIPELINE_VERSION` bump and a re-score, and the Brief no longer reads `signal_priority`.
- **Date:** 2026-10-02
- **Status:** Final

---

### AD-051: A Cargo Advisory Matches Only When the Build Compiles the Code It Names

- **Decision:** 2026-10-03, operator directive on Screenshot_3845. No schema change, no `PIPELINE_VERSION` bump; the `cargo_resolve` kv cache moves to v2.
  1. **Feature-level reachability, read not guessed.** The ACE lockfile scan's `cargo tree` run (already offline, `--locked`, run from an app-owned directory) also records each crate copy's resolved feature set (`--format "{p}|{f}"`, host and target sets unioned). `osv::reachability` reads the files an advisory's own text names (`crates/rmcp/src/transport/auth.rs`), parses the crate's registry checkout with `syn` from `lib.rs` down the `mod` chain, and evaluates every `#[cfg(..)]` on the way against that feature set.
  2. **Only a definite "not compiled" excludes.** A copy is dropped from a match only when EVERY named file is gated off. No named file, a file missing from the checkout, a `cfg` that is not a feature (`unix`, `test`, `target_os`), `#[path]`, a `mod` declared inside a macro, a parse failure, a missing feature cache (or one for another `Cargo.lock`) or a missing checkout all keep the advisory. The matcher reads the cache only and never runs cargo.
  3. **One place.** It is applied inside `osv::matching::get_matched_advisories`, so Preemption, the brief, the upgrade plan and the morning notification agree. The dropped copies are returned by `get_matched_advisories_with_not_compiled`; the brief lists them as "Not counted" with their ids, and the narration rules forbid presenting them.
  4. **The brief names a proven parent release.** When a transitive fix needs the parent to move and another project on the machine already runs a newer parent resolved past every advisory (`osv::parent_hint`, the read Preemption's upgrade plan already uses), the fix clause names that release and the evidence: "upgrade victauri-plugin to 0.9.0 (4da/src-tauri already runs it, resolved to rmcp 3.4.1)". Both versions join the brief's allowed version set.
- **Rationale:** the 2026-10-03 brief led Act now with GHSA-33f5 (rmcp's OAuth-client metadata validation) for atlas's bridge. The bridge builds rmcp 1.7.0 with only its server features (`cargo tree`): three of its four rmcp advisories sit in `transport/auth.rs` (`cfg(feature = "auth")`) and the reqwest client transport (`cfg(feature = "__reqwest")`), which that build does not contain. The one that applies, GHSA-9pj6 (the HTTP server's session table), was buried under the headline. And "upgrade victauri-plugin to pull in rmcp >= 2.1.0" left the user to find the release, although the facts to name it were on disk.
- **Considered:**
  - *Classify advisories as client- or server-side from their text:* Rejected. Keyword guesses would bury real findings, and accuracy-first forbids a guess either way. The file path and the crate's own `cfg` gates are evidence.
  - *Run `cargo metadata` / `cargo tree -e features` from the matcher:* Rejected. It would put a subprocess on Preemption's IPC path. The scan already runs cargo once per lockfile and caches the result against the lockfile hash.
  - *Demote instead of drop:* Rejected for code the build provably does not contain. That code is not a vulnerability of the project, and a demoted row still costs attention. The brief still names what it did not count.
  - *Mirror it in the MCP server's `vulnerability_scan` now:* Deferred. That tool has its own TypeScript reader (`mcp-4da-server/src/live/cargo-platform.ts`) and needs the same cache.
- **Date:** 2026-10-03
- **Status:** Final

---

### AD-052: Subscription Keys Renew Silently; the Purchase Key Is the Customer's Credential for Life

- **Decision:** 2026-10-05, operator directive ("monthly subscribers having to renew every month… must be fixed before launch"; then "streamline the monthly renewal… what is our best strategy at scale"). Ratifies the silent-renewal direction left open on 2026-09-27 (PR #361 closed as superseded).
  1. **The held key is the credential.** Near expiry (≤ 10 days left) the app sends its current `4DA-` key — nothing else — to `POST 4da.ai/api/license/renew` (`settings/license/renewal.rs`, `site/functions/api/license/renew.js`). The server verifies it against the app's own public key, reads the LIVE subscription for the email inside it from Stripe, and answers with a key valid to the paid period's end + 7 days. Stripe stays the only source of truth; no database, no revocation list.
  2. **A key of any age renews while the subscription is live.** The purchase-email key works on any computer for the life of the subscription: pasting an expired one exchanges it for the current key at activation. (#828 shipped a 60-day lapse bound; it added no security — every key for an email carries the same power, gated by the live subscription — and it is what forced a fresh key into the inbox every month.) The app's own background polling still stops 60 days after expiry, which bounds traffic from cancelled installs only.
  3. **No monthly key email once the app renews by itself.** A successful renew call marks the Stripe customer `renews_in_app`; `invoice.paid` then mints and stores the key (so email recovery hands out the newest) but does not mail it. Desktop builds without the renewal client never set the marker and keep receiving the key by email.
  4. **Never a downgrade, never a worse key.** Network errors, outages, 429/503 and refusals keep the current key, which runs to its own expiry. A returned key is installed only if it verifies, names the same email and expires later.
  5. **Revocation falls out.** Cancelled subscriptions stop renewing and lapse at period end; refunded / charged-back customers (`isRevoked`) are never renewed. **past_due gets a 7-day lease**, never the full period: Stripe advances the period when it *tries* to charge, so the period end is not proof of payment, and renewing to it gave every failed card a free month. The app renews every 12h inside that lease, so a customer who fixes their card never notices.
  6. **Narrow network surface.** Free, lifetime and Keygen keys never call. Subscribers call on a 12h cadence only inside the window, which opens a few days before the charge: about ten calls per billing period, most answered `current`, plus one when pasting an expired key. Cancelled installs keep asking every 12h for 60 days after expiry. Well under Stripe's rate limits at any plausible scale; a server-sent next-check time is the lever if it ever matters. Disclosed in NETWORK.md §2k and privacy policy §2.8; Terms §4.3 already described it.
  7. **The licence email is anchored at purchase.** Every key names the email of the first purchase (`signal_license_email`), and renewal finds the customer by it even after they change their email in the customer portal; mail goes to the current address. Without the anchor, an email change made renewals answer `not_entitled` and dropped a paying subscriber to Free (fixed in #850).
  8. **One mechanism.** The `4DA-LIC-` refresh-credential lease (`/api/license/refresh`, `ensureRefreshKey`) is deleted: no customer ever received that credential and no client ever called it.
- **Rationale:** Every renewal used to reach the customer only as an emailed key they had to click or paste. A monthly subscriber who ignored it was dropped to Free while still being billed, every month; at any scale that is churn and support load by construction. A monthly email saying "this replaces your previous key" also reads as a chore even when the app has already handled it, and on Resend's free tier (100/day) monthly key mail alone hits the cap at ~3,000 subscribers.
- **Considered:**
  - *Long-lived keys for subscribers (e.g. 1 year for monthly):* Rejected. A cancelled monthly would keep ~11 months of access, the exact leak fixed when expiries were aligned to billing periods.
  - *Online check on every launch:* Rejected. Violates INV-032 (local-first, works offline) and adds a network call per launch for every user.
  - *Accounts / sign-in instead of keys:* Rejected. Adds a login, a password-reset path and a user database to a product whose promise is local and private; the signed key already is an account identifier.
  - *A licensing vendor (Keygen, Lemon Squeezy, Paddle):* Rejected for now. Same lease model with a third party in the data path and a per-transaction fee; Stripe already holds the truth.
  - *Device limits on a key:* Deferred. Needs server state; revisit only if key sharing shows up in renew-call volume per key.
  - *Annual / lifetime only:* A pricing decision, not a fix; monthly remains on sale.
- **Date:** 2026-10-05
- **Status:** Final

### AD-053: Stripe (via Link) Is the Merchant of Record for Signal

- **Decision:** 2026-10-05, proposed by Claude after the subscription at-scale audit; takes effect when the operator enables Managed Payments in the Stripe Dashboard. Every Signal Checkout Session sets `managed_payments: { enabled: true }`. Stripe, through Link, becomes the seller of record: it calculates, collects, files and remits sales tax, VAT and GST in 80+ countries, localises the currency (Adaptive Pricing), picks the payment methods, sends receipts and invoices, and handles disputes and transaction-level support. 4DA keeps the product, the licence keys, the webhook and the renewal path unchanged (AD-052).
- **Rationale:** Checkout collected no tax at all. A seller outside the EU and UK owes VAT on digital services to consumers there from the FIRST sale (no threshold), and many other countries have digital-services regimes of their own. Doing it ourselves means Stripe Tax plus registrations and quarterly filings in each jurisdiction: a recurring accounting cost and a liability that grows with every new country, carried by a one-person company. The extra 3.5% per transaction (A$0.42 on a A$12 month) buys all of it, and prices in local currency remove the AUD friction for overseas buyers. Subscriptions created outside Managed Payments can never be moved into it, so the switch is cheapest before the first subscriber; none exists.
- **Considered:**
  - *Stripe Tax + own registrations (0.5%):* Cheaper per transaction, but the filing burden and liability stay with us. Revisit if volume makes 3% of revenue larger than the cost of a tax accountant plus registrations.
  - *Paddle / Lemon Squeezy:* Also merchants of record, but a rewrite of checkout, webhook and renewal against a new API, with a second company in the data path.
  - *Do nothing until revenue is material:* Rejected. The liability accrues from the first EU/UK sale, and subscriptions sold now could never be moved to Managed Payments later.
- **Consequences:** Statements read `LINK.COM* 4DA SYSTEMS`; Link may refund within 60 days and may cancel and delete a customer on a data-deletion request (renewal then answers `not_entitled`, as for any cancellation); customers can manage subscriptions at link.com as well as in our portal. Prices are tax-INCLUSIVE (Dashboard → Tax settings → "Include tax in prices"): Australian Consumer Law and EU/UK price-display rules require the advertised consumer price to be the total price, so A$12 shown is A$12 paid and the tax comes out of our margin. Terms §4.1/4.2/4.4/5.6 and the privacy processor table say so.
- **Date:** 2026-10-05
- **Status:** Accepted 2026-10-06 — the operator enabled Managed Payments in the Dashboard. Verified read-only the same day: status "Ready to use"; Include tax in prices = Yes; product 4DA Signal tax code `txcd_10202003` (Downloadable Software – business use), Managed Payments "Eligible".

### AD-054: The Dependency-Truth Engine Is the Product; Reading the Internet Serves It

- **Decision:** 2026-10-10, PENDING-DECISION Decision 10 (option C), approved by the operator ("I agree with all of your suggestions"). Pre-launch, with no marketing yet, so the reframe is cheap now and a retraction later.
  1. **The product is the engine.** The core of 4DA is the join of every lockfile on the machine against advisories, registry releases and changelogs. It produces version-confirmed findings, the exact fix path ("a lockfile refresh is enough" / "upgrade the direct parent X to Y"), what changed between versions and where the code imports it, and an ordered upgrade plan. Every surface and the MCP server are views of this one engine.
  2. **Front door and navigation.**
     - **Brief** (home): "anything I need to do today?" (AD-050).
     - **Preemption:** the worklist. Blind Spots and Knowledge Gaps fold into it as supporting views.
     - **Signal:** the stack-change stream. Lane 1 is rebuilt from the same deterministic facts as the Brief, not sliced from the PASIFA-scored feed.

     Main nav becomes three tabs; this amends doctrine rule 2.
  3. **Social and editorial reading becomes opt-in "interests"** and is off by default. The sources are HN, Lobsters, Mastodon, dev.to, Reddit, Lemmy, Bluesky, YouTube, HuggingFace, arXiv, Papers with Code, Stack Overflow, Product Hunt, X and generic RSS. Registries (crates.io, npm, PyPI, Go) and advisories (OSV, CVE) stay always-on because the engine needs them. The "worth knowing" Brief section and Signal's drawer draw on interests only when the user has turned them on.
  4. **One truth.** The Rust app engine and the TypeScript MCP engine must produce the same answers. Both are gated on a hermetic conformance corpus (real public repos, vendored lockfiles, pinned OSV records, adjudicated truth) in CI. The target is a single engine (a Rust core consumed by the MCP server); until then, the corpus is the contract.
  5. **Launch gates.** Launch happens only when all of these pass:
     - G1 conformance: P ≥ 99.5%, R ≥ 99% on lockfiles read, 0 silent drops, ≥ 30 repos, ≥ 8 formats.
     - G2 fix-path oracle: ≥ 95% of actions clear the advisory minimally; 0 recommended targets still vulnerable.
     - G3 upgrade impact: breaking-list precision ≥ 90%.
     - G4 Brief: 14 clean days; morning delivered ≥ 95%.
     - G5 Lane 1: Wilson lower bound ≥ 0.80 at n ≥ 80.
     - G6 resource budgets.
     - G7 agent evaluation delta.
     - G8 clean-VM installs, with signed Windows builds.
     - G9 7-day dogfood.
  6. **Tiers.**
     - **Free:** version-confirmed vulnerability findings and fix paths for all local projects (the current Preemption free floor), plus the free and open MCP server. Every competitor gives vulnerability alerts to individuals for free.
     - **Signal:** sells time saved on upgrades — the Upgrade Plan, upgrade impact (breaking changes matched to importing files), the narrated Brief, the stack-change stream and history. Blind Spots and Knowledge Gaps stay in Signal as supporting views, not as the reason to pay.
  7. **The bundled embedding model becomes an on-demand download.** The engine needs no embeddings. Only interests and natural-language search use them.
  8. **One-sentence description (amends AD-030):** *"4DA knows every dependency on your machine and tells you — and your coding agent — what changed and exactly what to run. Privately, locally."* Copy across README, site, installer metadata, locales and CLAUDE.md migrates in one change (Wave 2), enforced by the same retired-claims gate. The AD-030 line is superseded, not banned: it was true, but it led with the weakest capability.
- **Rationale:** measured 2026-10-09/10. Evidence is in memory `project_effectiveness_assessment_2026_10_09` and the plan in `.claude/plans/trajectory-2026-10-10.md`.
  - **Engine surfaces on the founder stack:**
    - Preemption: 27/29 correct, 0 wrong.
    - Brief facts: 17/17.
    - Signal Lane 1: 49/50 adjudicated.
    - MCP scan vs cargo/npm audit: P/R 1.00.
    - Blind panel by source: crates.io 29/30, npm 16/16.
  - **Social and editorial content:**
    - By source: dev.to 5/126, HN 5/72, Mastodon 0/35.
    - Lane 2: 0/10 twice.
    - Whole-feed precision: flat at 18–22% across three fix rounds.
    - Early-warning test on the corpus: 0/45 advisories on the founder's dependencies had a genuine social mention before the advisory; 1–2 of 154 across the whole corpus did.
    - Cost: social items are 92% of stored items (about 1.4 GB of 2.1 GB) and 97% of judged items (about 22.5k local judge calls in 14 days).
  - **Market:**
    - Developer news is not a paid category for individuals: Artifact shut down, ChatGPT Pulse was retired, TLDR is ad-funded.
    - Dependency security is free for individuals everywhere and paid by teams at $25–30 per developer.
    - "Dependabot is a noise machine" (F. Valsorda, 2026-02-20).
    - Coding agents select known-vulnerable versions with net security impact −98 vs +1,316 for humans (arXiv 2601.00205).
    - Ungrounded models fabricate about 1 in 16 dependency recommendations (Sonatype 2026, 258k recommendations).
  - **Generalization test (19 public repos, 11 lockfile formats):**
    - The TS engine reached P 100% / R 99.9%.
    - The Rust engine reached Cargo 100%, but npm R 76%, PyPI R 54% and Go P 8%.
    - The founder-stack figures held only because that stack is Cargo + pnpm. That is why "one truth" precedes the refocus.
- **Considered:**
  - *A — Signal (news) as the main feature:* Rejected. It is the weakest measured capability, and its precision is bounded by the source mix rather than by bugs; three fix rounds moved it nowhere.
  - *B — the Preemption tab as the main feature, product otherwise unchanged:* Rejected as incomplete. Framed as a vulnerability list it competes head-on with free Dependabot, OSV-Scanner, Socket and Snyk. The differentiation is the cross-project, local, fix-path-and-upgrade engine as a whole, with the Brief as the answer.
  - *D — status quo:* Rejected. It ships the weakest capability first and would show Go and Python developers wrong or missing findings.
  - *Delete social sources entirely:* Rejected. A minority of useful items (MCP and agent tooling tied to the project's domain) lives there. Opt-in keeps them for users who want them, honestly labelled.
- **Amends:**
  - AD-030: canonical line.
  - AD-050: worth knowing draws on opt-in interests.
  - AD-039: admission now starts at source enablement.
  - AD-025: tier contents.
  - Doctrine rule 2: three tabs.
  - `docs/strategy/INTELLIGENCE-RECONCILIATION.md`: input plane = lockfiles + advisories + registries; interests are optional.
- **Date:** 2026-10-10
- **Status:** Accepted. Implementation runs in waves:
  - Wave 1: engine parity, conformance corpus, fix paths, Phase 0 cleanups, MCP 6.1.0.
  - Wave 2: refocus — interests opt-in, deterministic Lane 1, Blind Spots/KG fold, on-demand embeddings, copy, tiers.
  - Wave 3: single engine, agent evaluation.
- **Status note (2026-10-11, Wave 2b data plane, schema 126):** decision 3 is live. `sources::source_class` names the stack sources (crates.io, npm, PyPI, Go, OSV, CVE), and every other source is an interest. That includes GitHub trending, which decision 3 does not list. Decision 3 says "off by default" without naming existing installs, so Phase 126 also turns every interest off on existing installs (the operator approved "social sources default-off"). Settings → Sources turns them back on. A source that is off is not fetched, embedded, scored, judged, admitted to the feed, or used as Blind Spots / Knowledge Gaps / worth-knowing evidence. Its rows and verdicts are kept. The same phase makes `source_vec` the only store for item embeddings.
- **Status note (2026-10-11, Wave 2 W2-6, no schema change):** decision 7 is live. Release installers no longer carry the nomic fp16 model (261 MB raw, ~234 MB compressed; 1.0.3's setup.exe was 279.7 MB): `bundle:resources` stops fetching it and `scripts/release-embedding-model.cjs` strips any copy before tauri bundles `src-tauri/models` (the mapping stays whole, as in #900, because tauri-build checks resources at compile time). `embeddings_providers::model_store` resolves the model bundled resource first, then the cache, and downloads only on demand: an interest turned on, a natural-language search, an embed call while an interest is on, or Settings → Intelligence → Download. It never downloads when Ollama serves embeddings or cloud embeddings are on. The download is the same pinned revision with every file's SHA-256 and size pinned, resumes with HTTP Range, and reports progress through `get_embedding_engine_status` (new state `not_downloaded`). Without the model, embeddings degrade to Ollama, else keyword/FTS; the engine surfaces never used them.

### AD-055: One Fix-Path Rule for a Transitive Copy, Read Before Inferred, With the Command Named

- **Decision:** 2026-10-10, AD-054 Wave 1-C (gate G2). No schema change, no `PIPELINE_VERSION` bump (AD-034: `score_item` is untouched; what 4DA says about how a fix lands changes), and the persisted plan envelope stays at its current schema (`UpgradeStep` is unchanged).
  1. **One rule.** `osv::fix_path::refresh_verdict(installed, target, requirements)` decides, for a copy no project declares, whether a lockfile refresh reaches the target: any requirement read for a parent that excludes the target sends the fix to that parent; every requirement admitting it makes a refresh enough; nothing readable falls back to semver compatibility (caret: same major ≥ 1.0, same minor below, any bump at `0.0.z`), and every rendering says when it was inferred. The Upgrade Plan step, the Preemption alert for an all-transitive package (the same sentence, `evidence::transitive_route_note`) and the Brief's `FixPath` all call it. The two npm-range parsers (`brief_facts::requirement_admits`, `osv::parent_hint::requirement_admits`) and the two npm-lockfile detectors (`install_drift::Lockfile`, the brief's `package-lock.json` probe) are now one each, in `osv::fix_path`.
  2. **Requirements are read before they are inferred.** The parent's requirement comes from the `package-lock.json` edge (npm records requirements; an exact spec there is a pin, not a resolution), else from the parent's installed manifest: cargo's registry checkout of that release (`$CARGO_HOME/registry/src/*/<name>-<version>/Cargo.toml`, Cargo semantics, `[dev-dependencies]` ignored) or the copy under the project's `node_modules` (hoisted or pnpm's `.pnpm` store, at exactly the edge's version). Cargo.lock and pnpm-lock resolutions are never read as pins (AD-050's 2026-10-02 finding stands).
  3. **A copy any of whose parents pins it is not "refresh is enough".** traefik/webui's js-yaml 3.13.1 has three parents on `^3.13` and mocha on exactly `3.13.1`; the blocking link is listed first, its copy gets no command, and the Brief walks that parent's chain.
  4. **The command is named for tools it can stand behind:** `npm update <pkg>`, `pnpm update <pkg> --depth Infinity` (`-r` at a pnpm workspace root), `yarn up -R <pkg>` (berry), `cargo update -p <pkg>@<installed> --precise <target>` (with "if Cargo reports a conflict, `cargo update -p` the locked crate it names, then rerun"). Yarn 1 has no command that moves one transitive copy in place, so none is named. A row holding direct and transitive copies says "bump where it is declared", then gives the transitive route — it no longer says only "Fixable now via a direct dependency bump".
  5. **Targets were already right and stay one function.** `osv::fix_target::clean_version` walks every known advisory of the package to the smallest version none affects; on the oracle it printed openssl 0.10.80 (GHSA-phqj-4mhp-q6mq affects 0.10.50..<0.10.80), where the TypeScript engine printed 0.10.79. A `last_affected` window with no later fix declines a clean claim (braces: "clears the advisories that have a fix").
- **Rationale:** fix-path oracle 2026-10-10, 22 cases across npm (v1–v3 lockfiles), pnpm (v5.4/v6), yarn 1 and Cargo in 9 public repos: apply exactly the recommended action in a copy, re-resolve, re-scan with osv-scanner 2.6.0, and check the target against OSV per published version. Before: Upgrade Plan 7/22 concrete-and-correct — 13 transitive Cargo/pnpm/yarn copies read "update the parent, or refresh the lockfile if its requirement admits it", including the three the TypeScript engine had left "waiting on upstream" (minimist, braces, mio) and openssl ("via native-tls"); one mixed row told a transitive copy to "bump"; js-yaml said "refresh is enough" where mocha pins it. The Brief, on its own semver rule, was 21/22 (js-yaml wrong) and named no command. After: both surfaces 22/22, every target the minimal clean version, 0 recommended targets still vulnerable, 0 advisories introduced elsewhere.
- **Considered:**
  - *Reading parent requirements from the npm/crates.io registry:* Rejected for this change — it puts a network call on Preemption's path; the installed manifest is already on disk wherever the project was built or installed, and the fallback says it is an inference.
  - *A new `Mechanism` variant (`lockfile_refresh`) in the work order:* Deferred — the MCP reader is fail-closed on the envelope schema, so it needs a coordinated schema bump with `@4da/mcp-server`.
  - *Naming the minimal parent release that admits a clean child from the registry:* Deferred for the same reason; a parent release is named only where a project here already resolved it (AD-051 rule 4).
- **Amends:** AD-050 rule 1 (the security fix path is this rule, not the brief's own), AD-049 (`lockfile_or_parent_update` steps now carry the decided route in the item text).
- **Amended 2026-10-12 (¶5, rule vectors ft-043 / ft-052):** a `last_affected` window is left at the first release the advisory data names above the bound, and the walk (`fix_target::walk_target`) keeps checking every advisory from there. Only a window no known release leaves (open-ended, or nothing named above its `last_affected`) declines the clean claim, and the target then still clears every advisory that has a way out — braces is unchanged. mistune 0.8.3 had been told 3.3.0, which GHSA-6m44-fpc8-c3rq still affects; it now gets 3.3.3 (gate G2). pyjwt 2.9.0's 2.15.0 is now claimed clean.
- **Date:** 2026-10-10
- **Status:** Final

---

### AD-056: One Dependency Engine, Reached by Extraction to a Pure Crate (wasm), Not by Native Binaries

- **Decision:** 2026-10-12, operator-approved ("apply your recommendations"). It implements AD-054 rule 4 ("one truth"; target: a single engine).
  1. **The route to one engine is a pure Rust crate compiled to WebAssembly, not per-platform native binaries.**
     - `crates/fourda-depengine` holds the dependency logic with no file system, network, database or clock: lockfile reading over host-supplied text, version ordering, the OSV affected-window evaluation, fix targets, fix paths and range checks.
     - The app links it natively. The MCP server would load it as a single `.wasm` file inside `@4da/mcp-server`.
     - The native optionalDependencies route (6–7 per-platform npm packages, unsigned executables, a TypeScript fallback that keeps two engines) is **retired** from the trajectory plan.
  2. **Extraction (Stage C0) starts now; it is internal and reversible.**
     - The crate stays FSL-1.1-Apache-2.0 like the app, and nothing ships outside the 4DA repo.
     - Each step keeps the conformance corpus at 1.0 and the shared rule vectors green.
     - CI proves the crate builds for `wasm32-unknown-unknown` with zero imports.
     - Order:
       1. the pure version/advisory/fix-target modules;
       2. inventory matching split from the database;
       3. lockfile readers behind a host `FileSource`;
       4. fix-path/parent hints with a `needs` round-trip;
       5. a Rust `range_check`;
       6. the wasm running the corpus and vectors under Node in CI.
  3. **Shipping the wasm inside the MCP package (Stage C1 onward) waits for the operator's licence decision.**
     - The MCP is Apache-2.0 for ecosystem adoption; the extracted crate would have to be Apache-2.0 (L1, recommended), ship FSL inside an Apache package (L2), or not ship (L3).
     - Relicensing is irreversible for released versions, so it is the operator's call (PENDING-DECISION Decision 13 item 4).
     - Once it is decided, the migration runs behind `FOURDA_ENGINE=ts|shadow|wasm`. The TypeScript duplicates are deleted only after a shadow period with 0 differences on the corpus, the G7 task set and the operator's machine for 14 days.
  4. **The MCP 6.2.4 `refreshInferred` fallback stays.**
     - It is AD-055 rule 1 (an unreadable requirement falls back to semver compatibility, and says so), the same rule the app's Rust engine follows.
     - A pinned parent is readable, so the inference does not apply to it.
- **Rationale:** the two engines exist for historical reasons, not design. The MCP was a TypeScript reader of the app's database (Feb 2026); standalone mode (Mar) and "MCP-first" vulnerability scanning (Apr) gave it its own engine, because the Rust logic was tied to the app's database and files and could not be compiled for Node. Measured once Stages A+B compared them (2026-10-10..12):
  - **Five rules were fixed separately in both engines in three days:**
    - Go `/go.mod`-only modules (4DA #912 / MCP #27);
    - pnpm tarball-keyed entries (#912 / MCP #27);
    - uv/poetry VCS sources (#912 / MCP #27);
    - PEP 440 local labels (#932 / MCP #33);
    - yarn aliases (#902 / MCP #27, #30).
  - **In three of the five, both engines had the same defect,** so the second engine did not act as a cross-check; the external corpus caught them.
  - **Wasm removes the cost without losing either distribution channel:** Tauri needs Rust; `npx` needs Node. A pure-core proxy measured 0.95 MB raw / 0.32 MB gzip with 0 imports (design: `.claude/plans/single-engine-design-2026-10-12.md` §3.3).
- **Considered:**
  - *Native binaries per platform:* Rejected. They mean 6–7 new npm package names, unsigned executables (antivirus risk; G8 is open) and a fallback that is the second engine.
  - *Keep two engines permanently, policed by A+B:* Rejected as the end state. It works (drift can no longer ship), but every rule is still written, reviewed and fixed twice. It remains the state until C1.
  - *Rewrite the MCP server in Rust, or the app in TypeScript:* Rejected. Shipping Rust over `npx` needs the native-binary route; a TypeScript/Electron app is larger and slower at the local work 4DA does.
- **Amends:** AD-054 rule 4 (names the vehicle), and the trajectory plan Phase 3 item 1 (native optionalDependencies → wasm).
- **Date:** 2026-10-12
- **Status:** Accepted (C0 executing; C1+ licence decided by AD-057)

---

### AD-057: The Pure Dependency-Rules Crate Becomes Apache-2.0 When It First Ships in the MCP; Everything Else Stays FSL

- **Decision:** 2026-11-01, operator-approved ("take the lead, apply your recommendations"; PENDING-DECISION Decision 13 item 4, option L1 as scoped).
  1. **Scope: `crates/fourda-depengine` only.** It is the IO-free rules library: lockfile reading over host-supplied text, version order, OSV affected-window evaluation, fix targets, fix paths, parent hints, held targets, range checks. It will be licensed Apache-2.0.
  2. **Everything that makes 4DA the product stays FSL-1.1-Apache-2.0:** ACE machine-wide discovery, the OSV and registry mirror and sync, the database, Brief, Preemption, the upgrade plan, PASIFA, the sources, history and verdicts, the UI, Team Relay. AD-054's "the product is the engine" means that whole machine-wide join, not the rules library inside it.
  3. **Timing: the relicence lands in the same change window as the first `@4da/mcp-server` release that ships the wasm,** after AD-056's 14-day zero-difference shadow run. Not before: both repositories are public, so a pushed Apache LICENSE is already "made available". Until that commit lands, the crate stays FSL and L3 remains possible. The npm publish that ships it keeps its own explicit operator go.
  4. **Mechanics for that change:**
     - `crates/fourda-depengine/LICENSE` (Apache-2.0) and a `NOTICE` carrying the 4DA attribution, which Apache §4(d) requires redistributors to keep;
     - Apache-2.0 SPDX headers and the Cargo `license` field;
     - the licence and SPDX gates allow Apache-2.0 under that one path;
     - the root NOTICE is regenerated;
     - `publish = false` stays (no crates.io) until decided otherwise.
     The "4DA" trademark is not licensed (Apache §6).
- **Rationale:**
  - The same rules are already public under Apache-2.0 in TypeScript, inside `@4da/mcp-server` (`src/live`: lockfile readers, OSV matching, fix paths, held dependencies; ~2.6k npm downloads a month). FSL on the Rust copy protected almost nothing that was not already permissively available.
  - The FSL source is public anyway, and each FSL release converts to Apache 3 years after it ships.
  - Keeping two engines kept costing double fixes: 5 rules in 3 days at measurement, then F-7, A6/A-1, D-4 and the held-blocked wording in late October.
  - One Apache wasm keeps the MCP a single-licence package, which is why the MCP is Apache (directories and legal reviews avoid FSL).
  - The CLA gives 4DA Systems sublicensing rights, and the crate's only authors are the operator's identities.
- **Considered:**
  - *L2, the FSL wasm inside the Apache package:* Rejected. A mixed-licence npm package reintroduces the friction the Apache split removed.
  - *L3, keep FSL and never ship the crate in the MCP:* Rejected as the end state. It makes AD-056's two-engine cost permanent while protecting rules that are already public.
  - *Relicense the whole app:* Rejected. The product's value (the machine-wide join, history, plan, Brief) is not public elsewhere, and FSL's competing-use clause still protects it.
- **Risks accepted:** a competitor may embed the rules library, and a commercial licence for it can no longer be sold. A released Apache version cannot be withdrawn. Future versions can still be released under another licence.
- **Amends:** the 2026-06-11 licence split (app FSL, MCP Apache), by adding one Apache crate inside the FSL repository, and AD-056 rule 3.
- **Date:** 2026-11-01
- **Status:** Accepted (takes effect with the first wasm-shipping MCP release)

### AD-058: STREETS Is Deleted
- **Decision:** 2027-01-02, by the operator. The STREETS course is deleted, not moved: the pages on 4da.ai (the landing page, seven modules and the income map, in 13 languages), the source lessons in `docs/streets`, the copy every installer carried, and the app code that only read them. The operator keeps a local archive. Last commit that holds it: `4f05fc521`.
- **Rationale:** STREETS was 93 of the 116 pages in the sitemap of a site about dependency safety, and almost nobody read it. Parts were out of date, including lessons selling "4DA Pro", a retired name. The app had carried 108 lesson files since the Playbook tab was retired in June 2026, with no screen that showed them.
- **Old addresses answer 404.** They do not redirect to the home page: a redirect to an unrelated page is a soft 404. `site/functions/streets/[[path]].js` gives that answer, because Cloudflare Pages keeps serving its stored copy of a removed page for up to a week.
- **Installer:** a Windows upgrade or uninstall removes the 108 files that 1.0.0 to 1.0.4 installed, by exact name (`src-tauri/windows/hooks.nsh`).
- **What stays, on purpose:**
  - `/api/streets/activate`. App 1.0.0 activates licences there (`NETWORK.md`). Removing it would break paying customers.
  - The `streets_*` names in Stripe metadata, which existing licences carry.
  - The `playbook_progress` table and the `streets_engine` column and field. They are in the released schema and the scoring output; dropping them is a migration of its own.
  - The STREETS Collection in the merch store.
- **Considered:**
  - *Move the lessons to a public GitHub repository, with redirects:* Recommended by the lead; the operator chose deletion.
- **Amends:** AD-022, which said the playbook stays free and publishes on 4da.ai.
- **Date:** 2027-01-02
- **Status:** Final

---

## Decision Template

When adding a new decision:

```markdown
### AD-NNN: [Short Title]
- **Decision:** [What was decided]
- **Rationale:** [Why this choice was made]
- **Considered:**
  - [Alternative 1]: [Why rejected]
  - [Alternative 2]: [Why rejected]
- **Date:** [When decided]
- **Status:** [Final/Active/Superseded/Deprecated]
```

---

*Decisions are made once and referenced often. Re-litigation requires new evidence.*