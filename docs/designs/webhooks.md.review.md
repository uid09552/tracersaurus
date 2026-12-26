# Review: webhooks

One fresh-context reviewer read `webhooks.md` on 2026-12-26 for security and design, without running anything. The findings are worked in; the revised text was not reviewed again. This is not approval.

| # | Rank | Finding | Answer |
| --- | --- | --- | --- |
| 1 | blocker | `ring` may be used only through rustls | `hmac` and `sha2`, already in the build |
| 2 | blocker | The switch for private addresses is global and can open cloud metadata | Permission per host, exact ranges, metadata always refused |
| 3 | blocker | The API diff is not complete | Written out, with `ChangeEntity`, the MCP tools and 409 |
| 4 | major | A changed address can leave no trace | `url_changed_at` in the change history |
| 5 | major | One tenant can starve the others | Limits per tenant and webhook, waiting limit, automatic pause, 5 webhooks instead of 20 |
| 6 | major | Nothing deletes old deliveries and jobs | `purge_webhook_deliveries` |
| 7 | major | Ordering by `actualAt` fails for corrections | `recordedAt` is sent |
| 8 | major | Both job kinds share one index; default of 5 attempts | Index per kind, attempts set when stored |
| 9 | major | Addresses are stored in clear text; a key change breaks all receivers | Both stated, the first as a risk in the ADR; the start fails without a key. A second, previous key is not included |
| 10 | major | Scenarios missing | Added; worker scenarios run as named tests |
| 11 | major | ETag in the body breaks the convention | `getWebhook` and the header |
| 12–17 | nit | States, restart, 422 text, ADR lines, rollout, `security.md` | Worked in |
| 18 | nit | Corrections and the delivery panel could come later | Kept: without corrections a receiver stays wrong |
