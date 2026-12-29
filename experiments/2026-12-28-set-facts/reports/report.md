# Drafting by a set's own facts

| check | passed | |
|---|---|---|
| every set is there | yes | ok |
| at least 97% of the drafts are read in every set | yes | 98.0% |
| random results read zero, with the right SE (facts) | yes | mean z +0.01, spread 0.95, 120 deals |
| win rate alone reads worse by 3 SEs in every set (facts) | yes | closest -9.7 SEs |
| random results read zero, with the right SE (names) | yes | mean z -0.30, spread 0.70, 30 deals |
| win rate alone reads worse by 3 SEs in every set (names) | yes | closest -7.0 SEs |

**Verdict: NOT SETTLED**

Set-facts less general, mean of LTR and NEO: +0.091 (0.080) on facts, -0.803 (0.107) on names.

Points of game win rate (SE), by the set's own results.

| set | arms | decks differ | on facts | without player controls | on names | without player controls |
|---|---|---|---|---|---|---|
| LTR | set-facts - shipped | 99% | +0.691 (0.114) | +0.404 (0.127) | -1.210 (0.162) | -1.632 (0.174) |
| LTR | set-facts - general | 99% | +0.489 (0.105) | +0.501 (0.120) | -0.848 (0.146) | -0.831 (0.159) |
| LTR | general - shipped | 99% | +0.202 (0.084) | -0.096 (0.095) | -0.362 (0.116) | -0.801 (0.127) |
| LTR | gihwr-only - shipped | 100% | -1.673 (0.117) | -2.151 (0.132) | -1.783 (0.149) | -2.280 (0.162) |
| NEO | set-facts - shipped | 97% | +0.097 (0.119) | +0.051 (0.129) | -0.754 (0.155) | -0.995 (0.166) |
| NEO | set-facts - general | 95% | -0.308 (0.122) | -0.197 (0.132) | -0.758 (0.156) | -0.662 (0.167) |
| NEO | general - shipped | 98% | +0.405 (0.091) | +0.248 (0.102) | +0.004 (0.132) | -0.333 (0.142) |
| NEO | gihwr-only - shipped | 100% | -2.138 (0.149) | -2.949 (0.162) | -2.671 (0.202) | -3.525 (0.219) |
| EOE | set-facts - shipped | 96% | +0.053 (0.089) | -0.097 (0.099) | -0.185 (0.112) | -0.336 (0.123) |
| EOE | set-facts - general | 95% | -0.219 (0.077) | -0.245 (0.086) | -0.220 (0.098) | -0.201 (0.106) |
| EOE | general - shipped | 97% | +0.273 (0.098) | +0.148 (0.109) | +0.035 (0.126) | -0.135 (0.136) |
| EOE | gihwr-only - shipped | 100% | -2.926 (0.303) | -2.979 (0.317) | -2.316 (0.332) | -2.303 (0.349) |

The same, by the general judges:

| set | arms | deck score | C | C+ |
|---|---|---|---|---|
| LTR | set-facts - shipped | -1.292 (0.051) | -0.582 (0.059) | -0.522 (0.061) |
| LTR | set-facts - general | -0.831 (0.054) | -0.919 (0.062) | -0.870 (0.063) |
| LTR | general - shipped | -0.461 (0.036) | +0.337 (0.045) | +0.348 (0.046) |
| LTR | gihwr-only - shipped | -1.296 (0.070) | -1.148 (0.070) | -1.439 (0.077) |
| NEO | set-facts - shipped | -0.434 (0.037) | +0.073 (0.057) | +0.066 (0.057) |
| NEO | set-facts - general | -0.107 (0.035) | -0.457 (0.053) | -0.440 (0.055) |
| NEO | general - shipped | -0.327 (0.038) | +0.530 (0.060) | +0.506 (0.060) |
| NEO | gihwr-only - shipped | -1.723 (0.076) | -1.373 (0.081) | -1.626 (0.084) |
| EOE | set-facts - shipped | -0.219 (0.037) | +0.179 (0.058) | +0.200 (0.062) |
| EOE | set-facts - general | +0.014 (0.033) | -0.351 (0.049) | -0.409 (0.051) |
| EOE | general - shipped | -0.233 (0.040) | +0.530 (0.062) | +0.609 (0.066) |
| EOE | gihwr-only - shipped | -1.695 (0.058) | -2.028 (0.084) | -2.826 (0.091) |

| set | decks | games | set's fit over judge C, 1e-4 log loss a game | card ridge |
|---|---|---|---|---|
| LTR | 195,482 | 919,035 | +7.914 (0.410) | [1000.0, 300.0] |
| NEO | 128,054 | 587,909 | +6.142 (0.454) | [1000.0, 1000.0] |
| EOE | 119,082 | 518,339 | +0.535 (0.327) | [3000.0, 1000.0] |

Each half of the drafts, set-facts less shipped: LTR facts +0.929 (0.179) and +0.453 (0.140); LTR names -1.156 (0.253) and -1.264 (0.202); NEO facts -0.435 (0.196) and +0.597 (0.136); NEO names -1.169 (0.238) and -0.364 (0.198); EOE facts +0.047 (0.125) and +0.060 (0.127); EOE names -0.278 (0.163) and -0.089 (0.153).

Mean facts of the decks:

| set | fact | shipped | general | set-facts | gihwr-only |
|---|---|---|---|---|---|
| LTR | score | 9.79 | 9.39 | 8.67 | 8.68 |
| LTR | creatures | 7.54 | 7.94 | 10.92 | 7.23 |
| LTR | removal | 6.62 | 7.93 | 6.50 | 6.77 |
| LTR | early | 6.24 | 7.90 | 7.74 | 5.80 |
| LTR | heavy | 2.00 | 1.80 | 2.49 | 1.96 |
| LTR | cmc_mean | 2.55 | 2.49 | 2.65 | 2.58 |
| LTR | q_mean | 0.79 | 0.76 | 0.70 | 0.77 |
| LTR | n_colors | 2.00 | 2.00 | 2.01 | 2.29 |
| LTR | off2_spells | 0.00 | 0.00 | 0.02 | 0.90 |
| LTR | lands | 17.00 | 17.00 | 17.01 | 17.13 |
| LTR | duals | 0.00 | 0.00 | 0.00 | 0.00 |
| NEO | score | 7.84 | 7.57 | 7.48 | 6.40 |
| NEO | creatures | 14.56 | 14.65 | 13.84 | 13.90 |
| NEO | removal | 4.70 | 5.86 | 5.64 | 4.28 |
| NEO | early | 10.35 | 11.29 | 10.58 | 9.93 |
| NEO | heavy | 2.96 | 2.48 | 2.62 | 2.96 |
| NEO | cmc_mean | 2.73 | 2.63 | 2.66 | 2.69 |
| NEO | q_mean | 0.64 | 0.62 | 0.61 | 0.59 |
| NEO | n_colors | 2.00 | 2.00 | 2.00 | 2.27 |
| NEO | off2_spells | 0.00 | 0.01 | 0.00 | 0.87 |
| NEO | lands | 17.00 | 17.00 | 17.00 | 17.17 |
| NEO | duals | 0.17 | 0.15 | 0.14 | 0.26 |
| EOE | score | 7.61 | 7.42 | 7.43 | 6.19 |
| EOE | creatures | 12.03 | 12.53 | 11.83 | 12.18 |
| EOE | removal | 7.81 | 8.28 | 8.41 | 6.74 |
| EOE | early | 7.24 | 8.43 | 7.91 | 7.14 |
| EOE | heavy | 4.21 | 3.82 | 3.92 | 3.52 |
| EOE | cmc_mean | 3.14 | 3.03 | 3.06 | 3.05 |
| EOE | q_mean | 0.53 | 0.52 | 0.52 | 0.59 |
| EOE | n_colors | 2.00 | 2.00 | 2.00 | 2.98 |
| EOE | off2_spells | 0.00 | 0.01 | 0.00 | 3.59 |
| EOE | lands | 17.01 | 17.01 | 17.01 | 17.92 |
| EOE | duals | 0.03 | 0.03 | 0.03 | 0.16 |
