# IronVoxel 1.0.0-rc.1 headless benchmark

Original Chinese document: [IronVoxel-Benchmark.md](IronVoxel-Benchmark.md)

On 2026-12-21, `iv measure` was run as a Rust release build on Windows x86_64 with an Intel Core i7-11800H. Each test was warmed up once, followed by 31 measured batches. Samples were sorted by duration, taking the 16th and 30th samples. Results are in milliseconds per batch.

| Workload | Median time | 95th percentile | Check value |
| --- | ---: | ---: | ---: |
| 10,000 entities, 4,096 sequential searches | 5.5709 | 8.2392 | 20478640 |
| Same entities and IDs, 4,096 indexed lookups | 0.0616 | 0.0798 | 20478640 |
| 10,000 entities, 100 rounds of position updates | 0.6131 | 0.9115 | 1191778304 |
| 131,072 terrain edits, cloning a copy-on-write snapshot 1,000 times | 0.7192 | 0.9252 | 32 |
| Validate and iterate over 131,072 area updates | 1.2020 | 1.4890 | 131072 |

Both lookups use the same set of sparse IDs, and their sums of positions match. Snapshots share underlying data, and the check value is the number of pages. Area updates only validate and count records. Timing excludes startup, table construction, disk I/O, network transfer, and graphics rendering. The data compares CPU workloads on this machine and cannot be used to estimate game frame rates or multiplayer capacity.
