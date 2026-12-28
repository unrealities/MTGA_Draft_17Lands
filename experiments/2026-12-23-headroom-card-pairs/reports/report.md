# Headroom B: card names and pairs

| check | passed | |
|---|---|---|
| every set and both halves are there | yes | ok |
| C beats the controls by 3 SEs | yes | +33.25 (0.24) |
| no synergy planted, none found (under 2 SEs or under 0.3) | yes | +0.01 (0.03) |

Gain, 1e-4 log loss a game (SE). A game-win-rate spread of 1 point is about 2.

| over | what is added | gain |
|---|---|---|
| C - controls | judge C over the player alone | +33.25 (0.24) |
| facts - C | C's facts and lands, refit in the set | +4.87 (0.11) |
| colors - facts | + main colors | +4.21 (0.09) |
| cards - colors | + card names | +4.17 (0.09) |
| pairs - cards | + pairs of cards | +2.24 (0.06) |
| boost - cards | LightGBM on facts and card counts, over card names | -1.77 (0.12) |
| cards - C | card names, over C | +13.25 (0.17) |
| pairs - C | pairs, over C | +15.49 (0.18) |
| boost - C | LightGBM, over C | +11.49 (0.13) |
| cards-half - colors | card names from half the drafts | +1.08 (0.10) |
| pairs-half - cards-half | pairs from half the drafts | +1.39 (0.05) |

| planted synergy | there | recovered |
|---|---|---|
| dense | +2.94 (0.18) | -0.10 (0.06) |
| sparse | +2.79 (0.17) | +0.07 (0.05) |
| none | +0.00 (0.00) | +0.01 (0.03) |

**Card names: HEADROOM IN CARD NAMES.**

**Synergy: NOT USABLE FROM THIS DATA.**

| set | decks | cards | pairs | card names - C | pairs - card names | LightGBM - card names |
|---|---|---|---|---|---|---|
| BLB | 192165 | 265 | 17600 | +15.15 (0.57) | +6.27 (0.33) | -0.13 (0.36) |
| DFT | 182485 | 273 | 20261 | +13.54 (0.58) | +2.65 (0.30) | -2.09 (0.40) |
| DMU | 227543 | 257 | 19483 | +12.91 (0.53) | +5.72 (0.36) | +1.48 (0.40) |
| DSK | 212542 | 270 | 20766 | +10.54 (0.51) | +3.35 (0.29) | -1.47 (0.38) |
| EOE | 126210 | 281 | 13930 | +6.20 (0.50) | +1.06 (0.14) | -2.16 (0.41) |
| FDN | 164670 | 277 | 16944 | +13.47 (0.57) | +1.27 (0.12) | -2.35 (0.37) |
| FIN | 169376 | 334 | 19191 | +10.64 (0.53) | +4.02 (0.32) | -0.62 (0.39) |
| FRA | 97486 | 268 | 13276 | +16.93 (0.89) | +1.66 (0.32) | -1.46 (0.63) |
| HOB | 66679 | 179 | 5960 | +14.61 (0.99) | +0.82 (0.19) | -2.18 (0.65) |
| KTK | 42887 | 236 | 7320 | +6.58 (1.11) | +0.51 (0.18) | -1.48 (0.90) |
| LTR | 206468 | 255 | 15969 | +23.11 (0.66) | +1.85 (0.17) | -2.36 (0.40) |
| MSH | 79815 | 273 | 11550 | +11.12 (0.77) | +0.60 (0.13) | -2.91 (0.55) |
| NEO | 134456 | 278 | 15729 | +16.88 (0.72) | +1.83 (0.31) | -3.35 (0.47) |
| OTJ | 236417 | 353 | 26947 | +13.98 (0.50) | +1.75 (0.15) | -1.97 (0.33) |
| SNC | 172144 | 254 | 15737 | +18.41 (0.65) | +1.04 (0.18) | -3.39 (0.40) |
| SOS | 129005 | 313 | 15884 | +14.53 (0.70) | +3.23 (0.31) | -1.68 (0.48) |
| TDM | 123147 | 269 | 17648 | +14.10 (0.71) | +2.10 (0.26) | -1.11 (0.48) |
| TLA | 123437 | 276 | 16306 | +14.00 (0.74) | +2.02 (0.29) | -3.45 (0.51) |
| TMT | 35791 | 184 | 4477 | +5.11 (1.08) | +0.82 (0.39) | -0.87 (0.92) |
