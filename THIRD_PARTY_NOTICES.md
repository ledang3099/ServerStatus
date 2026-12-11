# 第三方声明

本发行包包含或链接以下第三方组件。各组件版权归其作者所有，按各自许可证分发；许可证全文随各组件源码发布（Rust crate 见 crates.io 对应版本，前端依赖见 npm 对应版本）。

## 派生来源

| 组件 | 来源 | 许可证 | 说明 |
|---|---|---|---|
| ServerStatus-Rust | 提交 255ff339 | Apache-2.0 | 本项目的派生基础，修改见 CHANGES.md；全文见 LICENSE |
| Hotaru 主题（hotaru_theme_for_RustVersion） | 提交 4be7d40 | MIT | `web/themes/hotaru`、`themes-src/hotaru`；许可全文见 `web/themes/hotaru/LICENSE.txt`。已移除原仓库附带的第三方插画素材 |
| Semantic UI 2.x（CSS） | Hotaru 主题自带 | MIT | `web/themes/hotaru/css/semantic.min.css`，文件头保留原版权声明 |
| Vue 3、axios、core-js | Hotaru 主题依赖（见 package-lock.json） | MIT | 打包于 `web/themes/hotaru/js/` |
| React、Tailwind CSS 等 | 上游默认主题构建产物 | MIT | `web/static/`，随上游一同分发 |

## Rust 依赖

- `self_cell`（Apache-2.0 OR GPL-2.0-only）按 Apache-2.0 使用。
- `smartstring`（MPL-2.0）未经修改，源码可从 https://crates.io/crates/smartstring/1.0.1 获取。
- 其余 crate 均为 MIT、Apache-2.0、BSD、ISC、Unicode、Zlib、Unlicense 等宽松许可证。

服务端与 Client 静态链接 265 个 crate（x86_64-unknown-linux-musl，aarch64 相同）。许可证分布：MIT OR Apache-2.0 × 126；MIT × 52；Unicode-3.0 × 18；Apache-2.0 OR MIT × 16；MIT/Apache-2.0 × 9；Apache-2.0 × 5；BSD-3-Clause × 4；Unlicense/MIT × 4；Unlicense OR MIT × 3；Apache-2.0 OR ISC OR MIT × 3；ISC × 3；MIT OR Apache-2.0 OR Zlib × 2；Apache-2.0/MIT × 2；0BSD OR MIT OR Apache-2.0 × 1；ISC AND (Apache-2.0 OR ISC) × 1；ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) × 1；BSD-3-Clause OR MIT × 1；BSD-3-Clause/MIT × 1；Apache-2.0 / MIT × 1；MIT AND BSD-3-Clause × 1；MIT OR Zlib OR Apache-2.0 × 1；0BSD × 1；Apache-2.0 AND ISC × 1；Apache-2.0 OR BSL-1.0 × 1；Apache-2.0 OR GPL-2.0-only × 1；MPL-2.0+ × 1；CC0-1.0 × 1；Zlib OR Apache-2.0 OR MIT × 1；(MIT OR Apache-2.0) AND Unicode-DFS-2016 × 1；CDLA-Permissive-2.0 × 1；BSD-2-Clause OR Apache-2.0 OR MIT × 1。

| crate | 版本 | 许可证 |
|---|---|---|
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 |
| ahash | 0.8.11 | MIT OR Apache-2.0 |
| aho-corasick | 1.1.3 | Unlicense OR MIT |
| alloc-no-stdlib | 2.0.4 | BSD-3-Clause |
| alloc-stdlib | 0.2.2 | BSD-3-Clause |
| allocator-api2 | 0.2.18 | MIT OR Apache-2.0 |
| anstream | 0.6.13 | MIT OR Apache-2.0 |
| anstyle | 1.0.13 | MIT OR Apache-2.0 |
| anstyle-parse | 0.2.3 | MIT OR Apache-2.0 |
| anstyle-query | 1.0.2 | MIT OR Apache-2.0 |
| anyhow | 1.0.100 | MIT OR Apache-2.0 |
| argon2 | 0.5.3 | MIT OR Apache-2.0 |
| arrayvec | 0.7.4 | MIT OR Apache-2.0 |
| async-compression | 0.4.8 | MIT OR Apache-2.0 |
| async-trait | 0.1.89 | MIT OR Apache-2.0 |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT |
| aws-lc-rs | 1.16.2 | ISC AND (Apache-2.0 OR ISC) |
| aws-lc-sys | 0.39.1 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) |
| axum | 0.8.8 | MIT |
| axum-core | 0.5.6 | MIT |
| axum-extra | 0.12.5 | MIT |
| base64 | 0.21.7 | MIT OR Apache-2.0 |
| base64 | 0.22.0 | MIT OR Apache-2.0 |
| base64ct | 1.8.3 | Apache-2.0 OR MIT |
| bitflags | 2.10.0 | MIT OR Apache-2.0 |
| blake2 | 0.10.6 | MIT OR Apache-2.0 |
| block-buffer | 0.10.4 | MIT OR Apache-2.0 |
| brotli | 4.0.0 | BSD-3-Clause OR MIT |
| brotli-decompressor | 3.0.0 | BSD-3-Clause/MIT |
| bytes | 1.11.1 | MIT |
| cfg-if | 1.0.0 | MIT/Apache-2.0 |
| chrono | 0.4.43 | MIT OR Apache-2.0 |
| chumsky | 0.9.3 | MIT |
| clap | 4.5.57 | MIT OR Apache-2.0 |
| clap_builder | 4.5.57 | MIT OR Apache-2.0 |
| clap_derive | 4.5.55 | MIT OR Apache-2.0 |
| clap_lex | 0.7.7 | MIT OR Apache-2.0 |
| colorchoice | 1.0.0 | MIT OR Apache-2.0 |
| const-random | 0.1.18 | MIT OR Apache-2.0 |
| const-random-macro | 0.1.16 | MIT OR Apache-2.0 |
| cpufeatures | 0.2.12 | MIT OR Apache-2.0 |
| crc32fast | 1.4.0 | MIT OR Apache-2.0 |
| crunchy | 0.2.2 | MIT |
| crypto-common | 0.1.6 | MIT OR Apache-2.0 |
| csv | 1.3.0 | Unlicense/MIT |
| csv-core | 0.1.11 | Unlicense/MIT |
| deranged | 0.5.8 | MIT OR Apache-2.0 |
| digest | 0.10.7 | MIT OR Apache-2.0 |
| dirs-next | 2.0.0 | MIT OR Apache-2.0 |
| dirs-sys-next | 0.1.2 | MIT OR Apache-2.0 |
| displaydoc | 0.2.5 | MIT OR Apache-2.0 |
| either | 1.11.0 | MIT OR Apache-2.0 |
| email-encoding | 0.4.1 | MIT OR Apache-2.0 |
| email_address | 0.2.4 | MIT |
| encode_unicode | 1.0.0 | Apache-2.0 OR MIT |
| env_logger | 0.10.2 | MIT OR Apache-2.0 |
| equivalent | 1.0.1 | Apache-2.0 OR MIT |
| fastrand | 2.3.0 | Apache-2.0 OR MIT |
| flate2 | 1.1.9 | MIT OR Apache-2.0 |
| fnv | 1.0.7 | Apache-2.0 / MIT |
| form_urlencoded | 1.2.2 | MIT OR Apache-2.0 |
| futures-channel | 0.3.30 | MIT OR Apache-2.0 |
| futures-core | 0.3.31 | MIT OR Apache-2.0 |
| futures-io | 0.3.31 | MIT OR Apache-2.0 |
| futures-macro | 0.3.31 | MIT OR Apache-2.0 |
| futures-sink | 0.3.31 | MIT OR Apache-2.0 |
| futures-task | 0.3.31 | MIT OR Apache-2.0 |
| futures-util | 0.3.31 | MIT OR Apache-2.0 |
| generic-array | 0.14.7 | MIT |
| getrandom | 0.2.14 | MIT OR Apache-2.0 |
| getrandom | 0.3.4 | MIT OR Apache-2.0 |
| h2 | 0.4.4 | MIT |
| hashbrown | 0.14.3 | MIT OR Apache-2.0 |
| hashbrown | 0.16.1 | MIT OR Apache-2.0 |
| headers | 0.4.0 | MIT |
| headers-core | 0.3.0 | MIT |
| heck | 0.5.0 | MIT OR Apache-2.0 |
| hostname | 0.4.2 | MIT |
| http | 1.1.0 | MIT OR Apache-2.0 |
| http-body | 1.0.0 | MIT |
| http-body-util | 0.1.3 | MIT |
| httparse | 1.10.1 | MIT OR Apache-2.0 |
| httpdate | 1.0.3 | MIT OR Apache-2.0 |
| humantime | 2.1.0 | MIT/Apache-2.0 |
| hyper | 1.8.1 | MIT |
| hyper-rustls | 0.27.7 | Apache-2.0 OR ISC OR MIT |
| hyper-timeout | 0.5.2 | MIT OR Apache-2.0 |
| hyper-util | 0.1.19 | MIT |
| iana-time-zone | 0.1.60 | MIT OR Apache-2.0 |
| icu_collections | 2.1.1 | Unicode-3.0 |
| icu_locale_core | 2.1.1 | Unicode-3.0 |
| icu_normalizer | 2.1.1 | Unicode-3.0 |
| icu_normalizer_data | 2.1.1 | Unicode-3.0 |
| icu_properties | 2.1.2 | Unicode-3.0 |
| icu_properties_data | 2.1.2 | Unicode-3.0 |
| icu_provider | 2.1.1 | Unicode-3.0 |
| idna | 1.1.0 | MIT OR Apache-2.0 |
| idna_adapter | 1.2.1 | Apache-2.0 OR MIT |
| indexmap | 2.13.0 | Apache-2.0 OR MIT |
| ipnet | 2.9.0 | MIT OR Apache-2.0 |
| iri-string | 0.7.10 | MIT OR Apache-2.0 |
| is-terminal | 0.4.12 | MIT |
| itertools | 0.12.1 | MIT OR Apache-2.0 |
| itoa | 1.0.11 | MIT OR Apache-2.0 |
| jsonwebtoken | 10.3.0 | MIT |
| lazy_static | 1.5.0 | MIT OR Apache-2.0 |
| lettre | 0.11.19 | MIT |
| libc | 0.2.180 | MIT OR Apache-2.0 |
| litemap | 0.8.1 | Unicode-3.0 |
| lock_api | 0.4.11 | MIT OR Apache-2.0 |
| log | 0.4.29 | MIT OR Apache-2.0 |
| lru-slab | 0.1.2 | MIT OR Apache-2.0 OR Zlib |
| matchit | 0.8.4 | MIT AND BSD-3-Clause |
| md5 | 0.8.0 | Apache-2.0/MIT |
| memchr | 2.7.2 | Unlicense OR MIT |
| memo-map | 0.3.2 | Apache-2.0 |
| mime | 0.3.17 | MIT OR Apache-2.0 |
| mime_guess | 2.0.5 | MIT |
| minijinja | 2.15.1 | Apache-2.0 |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 |
| mio | 1.1.1 | MIT |
| no-std-compat | 0.4.1 | MIT |
| nom | 8.0.0 | MIT |
| num-bigint | 0.4.4 | MIT OR Apache-2.0 |
| num-conv | 0.2.0 | MIT OR Apache-2.0 |
| num-integer | 0.1.46 | MIT OR Apache-2.0 |
| num-traits | 0.2.18 | MIT OR Apache-2.0 |
| once_cell | 1.21.3 | MIT OR Apache-2.0 |
| openssl-probe | 0.2.1 | MIT OR Apache-2.0 |
| parking_lot | 0.12.1 | MIT OR Apache-2.0 |
| parking_lot_core | 0.9.9 | MIT OR Apache-2.0 |
| password-hash | 0.5.0 | MIT OR Apache-2.0 |
| pem | 3.0.4 | MIT |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 |
| pin-project | 1.1.5 | Apache-2.0 OR MIT |
| pin-project-internal | 1.1.5 | Apache-2.0 OR MIT |
| pin-project-lite | 0.2.14 | Apache-2.0 OR MIT |
| pin-utils | 0.1.0 | MIT OR Apache-2.0 |
| portable-atomic | 1.13.0 | Apache-2.0 OR MIT |
| potential_utf | 0.1.4 | Unicode-3.0 |
| powerfmt | 0.2.0 | MIT OR Apache-2.0 |
| ppv-lite86 | 0.2.17 | MIT/Apache-2.0 |
| pretty_env_logger | 0.5.0 | MIT/Apache-2.0 |
| prettyplease | 0.2.19 | MIT OR Apache-2.0 |
| prettytable-rs | 0.10.0 | BSD-3-Clause |
| proc-macro2 | 1.0.106 | MIT OR Apache-2.0 |
| prost | 0.14.3 | Apache-2.0 |
| prost-derive | 0.14.3 | Apache-2.0 |
| psm | 0.1.21 | MIT OR Apache-2.0 |
| quinn | 0.11.9 | MIT OR Apache-2.0 |
| quinn-proto | 0.11.14 | MIT OR Apache-2.0 |
| quinn-udp | 0.5.14 | MIT OR Apache-2.0 |
| quote | 1.0.36 | MIT OR Apache-2.0 |
| quoted_printable | 0.5.0 | 0BSD |
| rand | 0.9.2 | MIT OR Apache-2.0 |
| rand_chacha | 0.9.0 | MIT OR Apache-2.0 |
| rand_core | 0.6.4 | MIT OR Apache-2.0 |
| rand_core | 0.9.5 | MIT OR Apache-2.0 |
| regex | 1.12.2 | MIT OR Apache-2.0 |
| regex-automata | 0.4.13 | MIT OR Apache-2.0 |
| regex-syntax | 0.8.8 | MIT OR Apache-2.0 |
| reqwest | 0.13.1 | MIT OR Apache-2.0 |
| rhai | 1.24.0 | MIT OR Apache-2.0 |
| rhai_codegen | 3.1.0 | MIT OR Apache-2.0 |
| ring | 0.17.12 | Apache-2.0 AND ISC |
| rust-embed | 8.11.0 | MIT |
| rust-embed-impl | 8.11.0 | MIT |
| rust-embed-utils | 8.11.0 | MIT |
| rust_decimal | 1.35.0 | MIT |
| rustc-hash | 2.1.1 | Apache-2.0 OR MIT |
| rustls | 0.23.36 | Apache-2.0 OR ISC OR MIT |
| rustls-native-certs | 0.8.3 | Apache-2.0 OR ISC OR MIT |
| rustls-pki-types | 1.14.0 | MIT OR Apache-2.0 |
| rustls-platform-verifier | 0.6.2 | MIT OR Apache-2.0 |
| rustls-webpki | 0.103.10 | ISC |
| ryu | 1.0.17 | Apache-2.0 OR BSL-1.0 |
| same-file | 1.0.6 | Unlicense/MIT |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 |
| self_cell | 1.2.2 | Apache-2.0 OR GPL-2.0-only |
| serde | 1.0.228 | MIT OR Apache-2.0 |
| serde_core | 1.0.228 | MIT OR Apache-2.0 |
| serde_derive | 1.0.228 | MIT OR Apache-2.0 |
| serde_json | 1.0.149 | MIT OR Apache-2.0 |
| serde_path_to_error | 0.1.16 | MIT OR Apache-2.0 |
| serde_spanned | 1.0.4 | MIT OR Apache-2.0 |
| serde_urlencoded | 0.7.1 | MIT/Apache-2.0 |
| sha1 | 0.10.6 | MIT OR Apache-2.0 |
| sha2 | 0.10.8 | MIT OR Apache-2.0 |
| signal-hook-registry | 1.4.1 | Apache-2.0/MIT |
| signature | 2.2.0 | Apache-2.0 OR MIT |
| simd-adler32 | 0.3.9 | MIT |
| simple_asn1 | 0.6.2 | ISC |
| slab | 0.4.9 | MIT |
| smallvec | 1.13.2 | MIT OR Apache-2.0 |
| smartstring | 1.0.1 | MPL-2.0+ |
| socket2 | 0.6.2 | MIT OR Apache-2.0 |
| spin | 0.5.2 | MIT |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 |
| stacker | 0.1.15 | MIT OR Apache-2.0 |
| static_assertions | 1.1.0 | MIT OR Apache-2.0 |
| strsim | 0.11.1 | MIT |
| subtle | 2.5.0 | BSD-3-Clause |
| syn | 2.0.114 | MIT OR Apache-2.0 |
| sync_wrapper | 1.0.2 | Apache-2.0 |
| synstructure | 0.13.2 | MIT |
| sysinfo | 0.38.0 | MIT |
| term | 0.7.0 | MIT/Apache-2.0 |
| termcolor | 1.4.1 | Unlicense OR MIT |
| thin-vec | 0.2.13 | MIT/Apache-2.0 |
| thiserror | 1.0.58 | MIT OR Apache-2.0 |
| thiserror | 2.0.18 | MIT OR Apache-2.0 |
| thiserror-impl | 1.0.58 | MIT OR Apache-2.0 |
| thiserror-impl | 2.0.18 | MIT OR Apache-2.0 |
| time | 0.3.47 | MIT OR Apache-2.0 |
| time-core | 0.1.8 | MIT OR Apache-2.0 |
| time-macros | 0.2.27 | MIT OR Apache-2.0 |
| tiny-keccak | 2.0.2 | CC0-1.0 |
| tinystr | 0.8.2 | Unicode-3.0 |
| tinyvec | 1.6.0 | Zlib OR Apache-2.0 OR MIT |
| tinyvec_macros | 0.1.1 | MIT OR Apache-2.0 OR Zlib |
| tokio | 1.49.0 | MIT |
| tokio-macros | 2.6.0 | MIT |
| tokio-rustls | 0.26.4 | MIT OR Apache-2.0 |
| tokio-stream | 0.1.18 | MIT |
| tokio-util | 0.7.10 | MIT |
| toml | 0.9.11+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_datetime | 0.7.5+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_edit | 0.23.10+spec-1.0.0 | MIT OR Apache-2.0 |
| toml_parser | 1.0.6+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_writer | 1.0.6+spec-1.1.0 | MIT OR Apache-2.0 |
| tonic | 0.14.3 | MIT |
| tonic-build | 0.14.3 | MIT |
| tonic-prost | 0.14.3 | MIT |
| tower | 0.5.3 | MIT |
| tower-http | 0.6.8 | MIT |
| tower-layer | 0.3.3 | MIT |
| tower-service | 0.3.3 | MIT |
| tracing | 0.1.40 | MIT |
| tracing-attributes | 0.1.27 | MIT |
| tracing-core | 0.1.32 | MIT |
| try-lock | 0.2.5 | MIT |
| typenum | 1.17.0 | MIT OR Apache-2.0 |
| unicase | 2.7.0 | MIT/Apache-2.0 |
| unicode-ident | 1.0.12 | (MIT OR Apache-2.0) AND Unicode-DFS-2016 |
| unicode-width | 0.1.11 | MIT/Apache-2.0 |
| unicode-width | 0.2.2 | MIT OR Apache-2.0 |
| untrusted | 0.9.0 | ISC |
| url | 2.5.8 | MIT OR Apache-2.0 |
| utf8_iter | 1.0.4 | Apache-2.0 OR MIT |
| utf8parse | 0.2.1 | Apache-2.0 OR MIT |
| walkdir | 2.5.0 | Unlicense/MIT |
| want | 0.3.1 | MIT |
| webpki-roots | 1.0.5 | CDLA-Permissive-2.0 |
| winnow | 0.7.14 | MIT |
| writeable | 0.6.2 | Unicode-3.0 |
| yoke | 0.8.1 | Unicode-3.0 |
| yoke-derive | 0.8.1 | Unicode-3.0 |
| zerocopy | 0.7.32 | BSD-2-Clause OR Apache-2.0 OR MIT |
| zerofrom | 0.1.6 | Unicode-3.0 |
| zerofrom-derive | 0.1.6 | Unicode-3.0 |
| zeroize | 1.8.2 | Apache-2.0 OR MIT |
| zerotrie | 0.2.3 | Unicode-3.0 |
| zerovec | 0.11.5 | Unicode-3.0 |
| zerovec-derive | 0.11.2 | Unicode-3.0 |
| zmij | 1.0.17 | MIT |
