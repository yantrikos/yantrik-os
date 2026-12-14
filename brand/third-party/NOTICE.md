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
| Pi, Hermes, OpenClaw | no official logo with a confirmed licence found |
| xAI, Groq, Cohere, Together, NanoGPT, Nous and other catalogue providers | not in Simple Icons; official kits not yet checked |
