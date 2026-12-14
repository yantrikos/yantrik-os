# Third-party marks

Logos of other people's products, shown only to identify those products (nominative use, #1744).
They are never recoloured beyond the tint the interface applies at draw time, never cropped,
never combined with Yantrik's mark, and never a sign that the product endorses Yantrik. Each
logo is a trademark of its owner. `brand/` otherwise holds only Yantrik's own marks.

The mark shown for a harness, provider or model comes from Yantrik's own registry
(`crates/yantrik-ui-kit/src/brand.rs`) by an id the desktop verified, never from a name or image
the harness announces. A mark whose licence is unclear is not shipped; it keeps the monogram and
is listed under Pending.

Files live in `crates/yantrik-ui-kit/assets/brands/`. A test (`brand::tests`) fails when a file has
no row here, or a row has no licence.

## Where a mark may appear (the identity rule)

A mark is never a claim of identity: each kind of surface has its own lookup and none falls
through to another (`crates/yantrik-ui-kit/src/brand.rs`).

- **Minds and agents** (picker, chat, Agents, first run, approval card, the bar's working chip):
  **no mark for now** (`HARNESS_IDS` is empty). The `deepseek` harness is Yantrik's own
  OpenAI-compatible client, not DeepSeek's product, and Pi, Hermes, OpenClaw, Codex and Claude Code
  have no cleared mark. A mind or agent entry may come back only when both hold: the attaching
  process is proven to be that harness (its pid is in the cgroup of the manifest's `unit`, or its
  uid is that harness's own account; a manifest on disk is not enough, because the key a harness
  attaches under is its own choice), and the harness is the vendor's own product with a cleared
  mark. For an approval card `<key>:<conversation>` only the key counts, and only for a caller the
  shell confirmed.
- **Providers** (AI accounts, provider presets, onboarding): the catalogue's provider id. An
  account keeps its provider mark, and its vendor or router standing for model marks, only while
  its `base_url` host is the preset's own default host over the same scheme; for `ollama` and
  `lmstudio` that means a loopback host only. An edited preset URL, or a first-run "nearby" server
  on a LAN host, is `custom` for marks (`ai_accounts/marks.rs`).
- **Models**: a model's family mark shows only when its account's provider is that vendor itself,
  or one of the known routers and local runners (OpenRouter, Ollama, LM Studio, Hugging Face,
  NVIDIA, Cloudflare, Vercel; `ROUTERS` in `brand.rs`). A model listed by any other or custom
  OpenAI-compatible endpoint gets the monogram, because such an endpoint can list a model under
  any name.
- **Minds panel program groups** (Claude Code, Codex, Gemini CLI, …): pending, monogram.

Each shipped file's SHA-256 is pinned in `BRANDS` and tested.

## Shipped

Source: Simple Icons 16.41.0 (`develop` branch). Simple Icons' icon files are released under CC0-1.0
(https://github.com/simple-icons/simple-icons/blob/develop/LICENSE.md); the trademark remains the owner's.

| File | Product | Source URL | Licence | Fetched | Trademark owner |
|---|---|---|---|---|---|
| `anthropic.svg` | Anthropic | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/anthropic.svg | CC0-1.0 (path data) | 2026-12-14 | Anthropic, PBC |
| `claude.svg` | Claude | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/claude.svg | CC0-1.0 (path data) | 2026-12-14 | Anthropic, PBC |
| `ollama.svg` | Ollama | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/ollama.svg | CC0-1.0 (path data) | 2026-12-14 | Ollama, Inc. |
| `googlegemini.svg` | Google Gemini | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/googlegemini.svg | CC0-1.0 (path data) | 2026-12-14 | Google LLC |
| `google.svg` | Google | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/google.svg | CC0-1.0 (path data) | 2026-12-14 | Google LLC |
| `mistralai.svg` | Mistral AI | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/mistralai.svg | CC0-1.0 (path data) | 2026-12-14 | Mistral AI |
| `huggingface.svg` | Hugging Face | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/huggingface.svg | CC0-1.0 (path data) | 2026-12-14 | Hugging Face, Inc. |
| `perplexity.svg` | Perplexity | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/perplexity.svg | CC0-1.0 (path data) | 2026-12-14 | Perplexity AI, Inc. |
| `cloudflare.svg` | Cloudflare | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/cloudflare.svg | CC0-1.0 (path data) | 2026-12-14 | Cloudflare, Inc. |
| `nvidia.svg` | NVIDIA | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/nvidia.svg | CC0-1.0 (path data) | 2026-12-14 | NVIDIA Corporation |
| `openrouter.svg` | OpenRouter | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/openrouter.svg | CC0-1.0 (path data) | 2026-12-14 | OpenRouter, Inc. |
| `vercel.svg` | Vercel | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/vercel.svg | CC0-1.0 (path data) | 2026-12-14 | Vercel, Inc. |
| `deepseek.svg` | DeepSeek | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/deepseek.svg | CC0-1.0 (path data) | 2026-12-14 | Hangzhou DeepSeek Artificial Intelligence Co., Ltd. |
| `meta.svg` | Meta | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/meta.svg | CC0-1.0 (path data) | 2026-12-14 | Meta Platforms, Inc. |
| `lmstudio.svg` | LM Studio | https://raw.githubusercontent.com/simple-icons/simple-icons/develop/icons/lmstudio.svg | CC0-1.0 (path data) | 2026-12-14 | Element Labs, Inc. |

## Pending (monogram until cleared)

No Simple Icons entry, or no confirmed licence or brand guideline for a UI that identifies the
product. Not shipped.

| Product | Why pending |
|---|---|
| OpenAI, Codex | not in Simple Icons; brand guidelines not yet checked against use in a UI |
| Claude Code | no mark of its own in Simple Icons; the Claude mark is not used for it |
| DeepSeek harness (Yantrik's own client) | not DeepSeek's product; the DeepSeek provider and model-family marks stay |
| Pi, Hermes, OpenClaw | no official logo with a confirmed licence found |
| xAI, Groq, Cohere, Together, NanoGPT, Nous and other catalogue providers | not in Simple Icons; official kits not yet checked |
