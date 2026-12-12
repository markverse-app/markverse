# Native client dependencies and assets

MarkVerse's Rust editor and workbench are independently implemented. The control vectors in `assets/icons/` are MarkVerse's own designs; no Astrolith code or assets are included.

The pinned direct dependencies declare the following licenses:

| Dependency | Version | License |
| --- | --- | --- |
| GPUI Kit | 0.11.0 | Apache-2.0 |
| pulldown-cmark | 0.13.6 | MIT |
| syntect | 5.3.0 | MIT |
| markdown | 1.0.0 | MIT |
| html5ever | 0.27.0 | MIT OR Apache-2.0 |
| markup5ever_rcdom | 0.3.0 | MIT OR Apache-2.0 |
| log | 0.4.35 | MIT OR Apache-2.0 |
| unicode-segmentation | 1.13.3 | MIT OR Apache-2.0 |
| anyhow | 1.0.105 | MIT OR Apache-2.0 |
| serde | 1.0.229 | MIT OR Apache-2.0 |
| serde_json | 1.0.154 | MIT OR Apache-2.0 |
| regex | 1.13.2 | MIT OR Apache-2.0 |
| url | 2.5.9 | MIT OR Apache-2.0 |
| windows (`crates/win-jumplist`, Windows only) | 0.62.2 | MIT OR Apache-2.0 |
| STIX Two Math (`assets/fonts/STIXTwoMath-Regular.otf`) | 2.13b171 | OFL-1.1 |

Kit's GPUI/Base/Component code uses Apache-2.0. Its default asset provider supplies Lucide 1.43.0 icons for toolkit controls, licensed under ISC with Feather-derived icons under MIT. The complete upstream asset notice is retained in [LICENSES/LUCIDE-1.43.0.txt](LICENSES/LUCIDE-1.43.0.txt) and copied into native bundles.

`Cargo.lock` records the transitive dependency graph. This direct-dependency inventory is not a complete binary notice manifest; release packaging must assemble notices for the dependencies and assets actually distributed on each target.
