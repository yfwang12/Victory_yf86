# Stable8M world-entry runs

Each column covers 120 seconds beginning at the first world frame. Startup is measured separately. See the README for configuration and run order.

| metric | 1 Order (on) | 2 Prewarm (on) | 3 NoPrewarm (off) | 4 NoPrewarm (off) | 5 Prewarm (on) |
|---|---|---|---|---|---|
| order | 1 | 2 | 3 | 4 | 5 |
| mode | Order | Prewarm | NoPrewarm | NoPrewarm | Prewarm |
| prewarm | on | on | off | off | on |
| startup_s | 67.5 | 61.1 | 39.6 | 106.7 | 170.8 |
| world_frame | 3013 | 2867 | 1546 | 5634 | 9508 |
| waiting_at_world | 477 | 497 | 572 | 113 | 0 |
| queued_static | 0 | 384 | 474 | 98 | 0 |
| queued_plain | 0 | 98 | 82 | 9 | 0 |
| queued_unknown | 461 | 0 | 0 | 0 | 0 |
| all_ready_s | 102.7 | 113.7 | 114.4 | 19.6 | 0.1 |
| dropped_30s | 242901 | 224221 | 253031 | 240258 | 244610 |
| not_made_static_30s | 0 | 3032 | 47999 | 1267 | 0 |
| not_made_plain_30s | 0 | 30 | 3050 | 0 | 0 |
| not_made_unknown_30s | 61415 | 4 | 0 | 2 | 0 |
| pipelines_static_30s | 0 | 51 | 183 | 9 | 0 |
| dropped_120s | 725486 | 765312 | 794573 | 894800 | 898373 |
| not_made_static_120s | 0 | 3032 | 48134 | 1267 | 0 |
| not_made_plain_120s | 0 | 30 | 3050 | 0 | 0 |
| not_made_unknown_120s | 61415 | 4 | 0 | 2 | 0 |
| pipelines_static_120s | 0 | 51 | 185 | 9 | 0 |
| prewarm_queued | 4112 | 4112 | 0 | 0 | 4112 |
| adopted_made | 1533 | 1520 | 0 | 0 | 2193 |
| adopted_pending | 2011 | 1913 | 0 | 0 | 1349 |
| title_first | 1 | 1 | 0 | 0 | 1 |
| not_same | 0 | 0 | 0 | 0 | 0 |
| first_world_prewarmed_ready | 764 | 798 | 0 | 0 | 890 |
| first_world_prewarmed_in_wait | 1 | 0 | 0 | 0 | 0 |
| first_world_prewarmed_not_ready | 45 | 47 | 0 | 0 | 0 |
| first_world_title_ready | 1 | 0 | 805 | 843 | 0 |
| first_world_title_in_wait | 0 | 16 | 2 | 17 | 0 |
| first_world_title_not_ready | 0 | 2 | 63 | 7 | 0 |
| static_calls | 2010 | 2012 | 1868 | 1847 | 2010 |
| static_ms | 1070384 | 901239 | 1027703 | 454938 | 502907 |
| static_under_5ms | 367 | 369 | 157 | 1001 | 975 |
| static_500ms_up | 570 | 581 | 623 | 363 | 417 |
| loaded_calls | 2104 | 2111 | 1674 | 1606 | 2104 |
| loaded_ms | 76246 | 8411 | 11932 | 5336 | 4703 |
| missed_calls | 1 | 10 | 1 | 1 | 1 |
| missed_ms | 62 | 33 | 17 | 23 | 18 |
| made_static | 2010 | 2012 | 1868 | 1847 | 2010 |
| made_static_ms | 1086596 | 904111 | 1030784 | 457305 | 505340 |
| made_loaded | 2104 | 2111 | 1674 | 1606 | 2104 |
| made_loaded_ms | 85451 | 9549 | 12940 | 6233 | 5756 |
| made_missed | 1 | 10 | 1 | 1 | 1 |
| made_missed_ms | 72 | 38 | 18 | 24 | 18 |
| frames_120s | 4211 | 4386 | 4245 | 5330 | 5211 |
| seconds_covered | 120.0 | 120.0 | 120.0 | 120.0 | 120.0 |
| avg_fps_120s | 35.09 | 36.54 | 35.37 | 44.41 | 43.42 |
| low_1pct_fps_120s | 9.88 | 11.74 | 10.64 | 13.09 | 12.3 |
| p99_ms_120s | 79.8 | 70.8 | 75.4 | 62.5 | 63.5 |
| over_100ms_120s | 13 | 5 | 12 | 3 | 6 |
