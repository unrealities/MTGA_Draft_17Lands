# Headroom A: results (run 51390128523, 2026-12-23)

**Verdict: headroom. Check on real game results before any port.** Nothing is
ported from this run. All R0 checks passed, and gihwr-only read worse by 40 SEs
on C and 48 on the deck score judge.

Change from base in win-rate points (SE), with Suggest Deck choosing the deck:

| head | C | C+ | D | deck score judge |
|---|---|---|---|---|
| c-value | +0.619 (0.028) | +0.629 (0.029) | +0.183 (0.036) | -0.581 (0.021) |
| c-value-2 | +0.707 (0.029) | +0.718 (0.030) | +0.188 (0.038) | -0.683 (0.022) |
| no-curve | +0.007 (0.007) | +0.005 (0.007) | +0.008 (0.007) | +0.005 (0.005) |

If C also chooses among Suggest Deck's decks, c-value-2 reads +0.827 (0.029) on C.

- The line was 0.30 on C with D's upper bound above 0. Both C heads meet it, in
  nearly every set (FDN is under 0.30 with both, OTJ with c-value).
- **What changes:** about one more creature and one more removal spell a deck,
  and slightly lower average card quality. A quarter of top picks differ.
- **Why it isn't a gain yet:** C graded its own choices. D, from the same facts
  and data, sees about a quarter as much, and the deck score judge, which can't
  see creatures or removal, sees a loss. The judges disagree on whether the
  trade is worth it, so only game results can settle it.
- Rank regret did not move (+0.1 SE), but it is too weak here to count.
- **no-curve** looks harmless, so the 24-spell curve build joins the next
  simplification run.

The first start (run 51388839775) died on PyPI timeouts and was cancelled. Only
the workflow's install steps changed. Full tables: `reports/report.md`.
