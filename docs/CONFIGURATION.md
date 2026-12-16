# 4DA Configuration Reference

Almost every setting is changed in the app, under **Settings**. The app stores them in one JSON file,
`settings.json`. This page describes that file as the code reads it (`src-tauri/src/settings/types.rs`).
`scripts/check-configuration-doc.test.cjs` fails the build when the page names a key, an environment
variable or a folder the code does not use, or leaves a setting out. Defaults and ranges are copied from
the code by hand.

## Where the file is

| System | Path |
|--------|------|
| Windows | `%APPDATA%\com.4da.app\data\settings.json` |
| macOS | `~/Library/Application Support/com.4da.app/data/settings.json` |
| Linux | `~/.local/share/4da/data/settings.json` (under `$XDG_DATA_HOME` when that is set) |

The same folder holds the database (`4da.db`), the logs (`logs/`) and a backup of the settings
(`settings.json.bak`). A build run from a source checkout uses the checkout's own `data/` folder when it
exists. `FOURDA_DATA_DIR` moves the whole folder (see [Environment variables](#environment-variables)).

`data/settings.example.json` in the repository is a template to start from.

## Editing the file by hand

- Quit 4DA first. The app reads the file when it starts and rewrites it when a setting changes, so an
  edit made while it runs is overwritten.
- A key you leave out takes its default.
- A key 4DA does not know is ignored, and is gone after the next save.
- A value of the wrong type costs you the top-level block it sits in: that block goes back to its
  defaults, every other block is kept, and the file as it was is saved beside it as
  `settings.json.corrupt`.
- A number outside its range is moved to the nearest allowed value. The ranges are in the tables below.

## API keys and other secrets

Five values are secrets: `llm.api_key`, `llm.openai_api_key`, `x_api_key`, `translation.api_key` and
`license.license_key`. 4DA keeps them in the operating system's credential store (Windows Credential
Manager, macOS Keychain, Linux Secret Service), not in this file. Once the store verifiably holds a
secret, the file shows it as an empty string.

- When the credential store cannot hold a secret (a Linux session with no Secret Service, for example),
  the secret stays in `settings.json`, the file is restricted to your user account, and the app does not
  describe the secret as securely stored.
- A secret you type into the file is moved to the credential store the next time 4DA starts, when the
  store can hold it.

## `llm`

The language model you bring. 4DA sends a model nothing until you set one here.

```json
{
  "llm": {
    "provider": "none",
    "api_key": "",
    "model": "",
    "base_url": null,
    "openai_api_key": "",
    "embedding_model": "nomic-embed-text",
    "allow_cloud_embeddings": false
  }
}
```

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `provider` | string | `"none"` | `"none"`, `"anthropic"`, `"openai"`, `"openai-compatible"` or `"ollama"` |
| `api_key` | string | `""` | Key for the provider; empty for Ollama. A secret (see above) |
| `model` | string | `""` | Model name, spelled as the provider spells it |
| `base_url` | string or null | `null` | Server address for Ollama or an OpenAI-compatible endpoint. Must be `http` or `https`; plain `http` is accepted only for `localhost`, `127.0.0.1` and `::1`. Anything else is dropped |
| `openai_api_key` | string | `""` | An OpenAI key used only for embeddings, when `provider` is not OpenAI. A secret |
| `embedding_model` | string | `"nomic-embed-text"` | Embedding model for semantic search |
| `allow_cloud_embeddings` | boolean | `false` | Off: text is embedded on this machine only, whatever keys are set. On: text is sent to `api.openai.com` to be embedded |

## `rerank` and `llm_limits`

```json
{
  "rerank": {
    "enabled": true,
    "max_items_per_batch": 48,
    "min_embedding_score": 0.2,
    "daily_token_limit": 2000000,
    "daily_cost_limit_cents": 500,
    "reconciler_enabled": true
  },
  "llm_limits": {
    "daily_token_limit": 2000000,
    "daily_cost_limit_cents": 500
  },
  "embedding_threshold": 0.5
}
```

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `rerank.enabled` | boolean | `true` | Let the model re-rank scored items |
| `rerank.max_items_per_batch` | number | `48` | Most items sent to the model in one analysis. 1 to 200 |
| `rerank.min_embedding_score` | number | `0.2` | Lowest embedding score an item needs to be re-ranked. 0 to 1 |
| `rerank.daily_token_limit` | number | `2000000` | Tokens per day for re-ranking. `0` means no limit |
| `rerank.daily_cost_limit_cents` | number | `500` | US cents per day for re-ranking. `0` means no limit |
| `rerank.reconciler_enabled` | boolean | `true` | How the model's opinion is combined with the scoring pipeline's: on, the pipeline decides and the model may move a score by a bounded amount; off, the older equal blend |
| `llm_limits.daily_token_limit` | number | `2000000` | Tokens per day across all model calls. `0` means no limit |
| `llm_limits.daily_cost_limit_cents` | number | `500` | US cents per day across all model calls, by 4DA's own estimate. `0` means no limit |
| `embedding_threshold` | number | `0.5` | Embedding relevance threshold for the first scoring stage. 0 to 1 |

## `monitoring`

Background checks, the morning Brief and notifications.

```json
{
  "monitoring": {
    "enabled": true,
    "interval_minutes": 10,
    "notification_threshold": "high_and_above",
    "notification_style": "custom",
    "cleanup_max_age_days": null,
    "close_to_tray": null,
    "launch_at_startup": null,
    "morning_briefing": null,
    "briefing_time": null,
    "auto_briefing_on_critical": null,
    "respect_focus": null,
    "quiet_hours_start": null,
    "quiet_hours_end": null,
    "dnd_indefinite": null
  }
}
```

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `enabled` | boolean | `true` | Run the background checks |
| `interval_minutes` | number | `10` | Minutes between background checks. 1 to 1440 |
| `notification_threshold` | string | `"high_and_above"` | `"critical_only"`, `"high_and_above"` or `"all"` |
| `notification_style` | string | `"custom"` | `"custom"` (4DA's own popup) or `"native"` (the system's notification) |
| `cleanup_max_age_days` | number or null | `null` (30) | Days a fetched item is kept before the daily clean-up removes it. 7 to 365 |
| `close_to_tray` | boolean or null | `null` (on) | Closing the window hides 4DA in the tray instead of quitting |
| `launch_at_startup` | boolean or null | `null` (off) | Start 4DA when you sign in |
| `morning_briefing` | boolean or null | `null` (on) | Prepare the morning Brief |
| `briefing_time` | string or null | `null` (`"08:00"`) | Local time of the morning Brief, `HH:MM` |
| `auto_briefing_on_critical` | boolean or null | `null` | When `true`, prepare a Brief as soon as a critical signal is detected |
| `respect_focus` | boolean or null | `null` (on) | Hold notifications while a full-screen app, a presentation or the system's focus mode says you are busy. Held notifications are delivered afterwards, never dropped |
| `quiet_hours_start`, `quiet_hours_end` | string or null | `null` | Quiet hours in local time, `HH:MM`. Both must be set. The end may be earlier than the start: `22:00` to `07:00` wraps midnight |
| `dnd_indefinite` | boolean or null | `null` | Do Not Disturb with no end, until you turn it off |
| `dnd_until`, `last_briefing_date` | string | not written until used | Kept by the app: when a timed Do Not Disturb ends, and the day of the last morning Brief |

`interval_minutes` sets how often 4DA looks; it does not make a source answer more often. Each source also
has a shortest gap between two fetches that is fixed in the code. [NETWORK.md](../NETWORK.md) lists what is
contacted and how often.

## Sources

```json
{
  "rss_feeds": [],
  "disabled_default_rss_feeds": [],
  "youtube_channels": [],
  "disabled_default_youtube_channels": [],
  "twitter_handles": [],
  "disabled_default_twitter_handles": [],
  "x_api_key": "",
  "github_languages": []
}
```

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `rss_feeds` | array of strings | `[]` | Feed addresses you added |
| `disabled_default_rss_feeds` | array of strings | `[]` | Built-in feeds you turned off |
| `youtube_channels` | array of strings | `[]` | YouTube channel IDs you added. No API key is needed |
| `disabled_default_youtube_channels` | array of strings | `[]` | Built-in channels you turned off |
| `twitter_handles` | array of strings | `[]` | X accounts you added |
| `disabled_default_twitter_handles` | array of strings | `[]` | Built-in accounts you turned off |
| `x_api_key` | string | `""` | Your X API bearer token. A secret |
| `github_languages` | array of strings | `[]` | Programming languages to follow in GitHub's trending repositories |

There is no per-source block. Item counts and fetch intervals of a source are not settings.

## Projects

```json
{
  "context_dirs": [],
  "excluded_project_paths": []
}
```

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `context_dirs` | array of strings | `[]` | Folders 4DA reads for projects and their lockfiles. Empty entries and case-only duplicates are removed |
| `excluded_project_paths` | array of strings | `[]` | Project folders that must not count as your stack (test fixtures, scaffolding). An entry that starts with `!` does the opposite: it counts a project that would otherwise be left out as dormant or scratch |

## `privacy` and `network`

```json
{
  "privacy": {
    "llm_content_level": "full",
    "cloud_llm_disclosure_accepted": false,
    "activity_tracking_opt_in": false,
    "github_release_notes": false,
    "registry_lookups": true
  },
  "network": {
    "proxy_url": null
  }
}
```

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `privacy.llm_content_level` | string | `"full"` | What a cloud model is sent about an item: `"full"` (title and up to 2000 characters of content) or `"titles_only"` |
| `privacy.cloud_llm_disclosure_accepted` | boolean | `false` | A record that the cloud-model disclosure was shown when you set a key. It is a record only: no call checks it |
| `privacy.activity_tracking_opt_in` | boolean | `false` | Record which tabs you open, how long you view and what you search, in the local database, to improve relevance. Nothing is transmitted |
| `privacy.github_release_notes` | boolean | `false` | Read a dependency's release notes from its GitHub releases when the package ships none. GitHub then sees which repositories you depend on |
| `privacy.registry_lookups` | boolean | `true` | Check releases against npm, crates.io, PyPI and the Go module proxy, which sends them dependency names. Off: no registry is contacted and releases read as not checked, while advisory matching keeps running from the downloaded archive. Private names are never sent either way |
| `network.proxy_url` | string or null | `null` | Proxy for 4DA's requests, for example `"socks5://127.0.0.1:9050"` or `"http://proxy:8080"` |

## Feed shaping

```json
{
  "serendipity": {
    "enabled": true,
    "budget_percent": 8
  },
  "feed_composition": {
    "enabled": true,
    "top_n": 20,
    "comfort_pct": 70,
    "stretch_pct": 20,
    "horizon_pct": 10
  },
  "blind_spot_sensitivity": "normal",
  "auto_assess_blind_spots": true
}
```

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `serendipity.enabled` | boolean | `true` | Leave room for items outside your usual interests |
| `serendipity.budget_percent` | number | `8` | Share of the feed given to them. 0 to 100 |
| `feed_composition.enabled` | boolean | `true` | Keep a minimum share of less familiar items among the top results. Reorders only; no score changes |
| `feed_composition.top_n` | number | `20` | How many top results the shares apply to |
| `feed_composition.comfort_pct`, `stretch_pct`, `horizon_pct` | number | `70`, `20`, `10` | Shares of familiar, adjacent and far items. They need not add up to 100; the familiar share absorbs the rest |
| `blind_spot_sensitivity` | string | `"normal"` | How long a dependency may go unseen before Blind Spots lists it: `"aggressive"` (7 days), `"normal"` (14 days) or `"relaxed"` (30 days) |
| `auto_assess_blind_spots` | boolean | `true` | Re-run the model's triage of Blind Spots when the listed dependencies change. Needs a model and Signal |

## `locale` and `translation`

```json
{
  "locale": {
    "country": "US",
    "language": "en",
    "currency": "USD"
  },
  "translation": {
    "provider": "auto",
    "api_key": "",
    "auto_translate": true,
    "translate_descriptions": false,
    "cloud_translation_consent": false
  }
}
```

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `locale.country` | string | `"US"` | ISO 3166-1 country code |
| `locale.language` | string | `"en"` | BCP 47 language tag, for example `"ja"`, `"de"`, `"pt-BR"` |
| `locale.currency` | string | `"USD"` | ISO 4217 currency code |
| `translation.provider` | string | `"auto"` | `"auto"`, `"deepl"`, `"google"`, `"azure"`, `"ollama"` or `"llm"`. `"auto"` tries a dedicated translation service first, then the model |
| `translation.api_key` | string | `""` | Key for DeepL, Google or Azure. A secret |
| `translation.auto_translate` | boolean | `true` | Translate titles when items are fetched |
| `translation.translate_descriptions` | boolean | `false` | Translate descriptions too. Uses more of the service's quota |
| `translation.cloud_translation_consent` | boolean | `false` | Your consent to send text to a cloud translation service. Off by default |

Interface languages: en, ar, de, es, fr, hi, it, ja, ko, pt-BR, ru, tr, zh. The
[Multilingual Guide](MULTILINGUAL.md) covers setting up a translation service.

## `digest`

```json
{
  "digest": {
    "enabled": true,
    "frequency": "daily",
    "save_local": true,
    "output_dir": null,
    "min_score": 0.35,
    "max_items": 20,
    "generate_summaries": false,
    "email": null,
    "smtp": null
  }
}
```

| Key | Type | Default | Meaning |
|-----|------|---------|---------|
| `enabled` | boolean | `true` | Produce digests |
| `frequency` | string | `"daily"` | `"daily"`, `"weekly"` or `"realtime"` |
| `save_local` | boolean | `true` | Save each digest as a file |
| `output_dir` | string or null | `null` | Folder for saved digests. `null` uses 4DA's own data folder |
| `min_score` | number | `0.35` | Lowest relevance score an item needs to be included |
| `max_items` | number | `20` | Most items in one digest |
| `generate_summaries` | boolean | `false` | Have the model summarise the top items. Needs a model |
| `email` | string or null | `null` | Address to send digests to |
| `smtp` | object or null | `null` | Mail server for emailed digests: `host`, `port`, `username`, `password`, `from_address`, `use_tls`. 4DA reads `password` from this file but never writes it back |
| `last_sent` | string | not written until used | Kept by the app: when the last digest went out |

## Kept by the app

These keys are in the file because the app records something there. Leave them alone.

| Key | What it records |
|-----|-----------------|
| `onboarding_complete` | The first-run setup was finished |
| `auto_discovery_completed`, `discovery_consent` | Whether the first project scan ran, and whether you agreed to scanning your home folders (`true`, `false`, or `null` when never asked) |
| `locale_detected` | The one-time detection of your system's region and language has run |
| `license` | `tier` (`"free"`, `"signal"`, `"team"` or `"enterprise"`), `license_key` (a secret), `activated_at`, `trial_started_at`. `dev_unlock_all` works in development builds only and does nothing in a release build |
| `team_relay` | `null` unless this install joined a team: `enabled`, `relay_url`, `auth_token`, `team_id`, `client_id`, `display_name`, `role`, `sync_interval_secs` |
| `usage` | Read from older files and never written. Usage counters now live in `usage.json` |

## Environment variables

| Variable | What it does |
|----------|--------------|
| `FOURDA_DATA_DIR` | Use this folder for settings, database, logs and cache instead of the default one. Secrets of such a profile are kept apart from the default profile's in the credential store |
| `FOURDA_DB_PATH` | Use this database file |
| `ANTHROPIC_API_KEY`, `CLAUDE_API_KEY`, `OPENAI_API_KEY`, `OPENAI_KEY` | Noticed at set-up, where the app offers to import the key into the credential store. 4DA does not use a key from the environment unless you import it |
| `OLLAMA_HOST` | Noticed at set-up, and used as the Ollama address for embeddings when `llm.base_url` is not set |
| `OLLAMA_KEEP_ALIVE` | When set, 4DA leaves Ollama's keep-alive as you configured it and does not send its own |
| `RUST_LOG` | Log filter. The default is `info`; `RUST_LOG=debug` logs more |

## Keys this page used to list

Until December 2026 this page described `anthropic_api_key`, `openai_api_key`, `ollama_host` and
`ollama_model` at the top level, the blocks `analysis`, `sources`, `ace`, `behavior`, `cost_limits`,
`notifications`, `embedding`, `jobs` and `debug`, and the variable `FDD_LOG_LEVEL`. 4DA reads none of
them. If your `settings.json` has any, they were ignored and can be deleted.
