# YoriCamera — Android UI デザインシステム（DESIGN.md）

本ドキュメントは、YoriCamera の Android アプリ（Kotlin + Jetpack Compose / `minSdk = 24`）におけるビジュアル・レイアウト・モーション・アクセシビリティの設計指針を定義します。

実装の正本は [`android/app/src/main/kotlin/dev/yoricamera/app/ui/theme/YoriTheme.kt`](android/app/src/main/kotlin/dev/yoricamera/app/ui/theme/YoriTheme.kt) です。

---

## 1. デザイン原則

1. **カメラ映像が主役（Edge-to-Edge 全面プレビュー）**:
   - 画面全体（`enableEdgeToEdge()` + `Modifier.fillMaxSize()`）をライブカメラプレビューに充て、UI クロームは最小限の半透明フローティング HUD として重ねます。
   - 過度な装飾（ドロップシャドウ、グラデーション、不要な枠線、複雑な設定階層）を排除します。
2. **ワンタップ没入モード**:
   - プレビュー領域のタップで操作パネルとステータス表示を滑らかにフェードアウト／フェードインでき、配信中の画面焼付きや視認妨害を抑えます（配信・エンコードは継続）。
3. **単一アクセントカラーによる明確な選択状態**:
   - 有彩色はプライマリの **Electric Blue（`#3E6AE1`）** のみとし、アクティブな選択肢（解像度・FPS・ビットレート・レンズ）を瞬時に判別できるようにします。
4. **実用重視の厳選コントロール**:
   - 操作項目は **解像度・FPS・ビットレート・レンズ切替** の 4 種に限定し、日常の通話・配信で迷わず操作できる構成を維持します。

---

## 2. カラートークン（`YoriColors`）

| トークン名 | カラー値 | 用途 |
| --- | --- | --- |
| `ElectricBlue` | `#3E6AE1` | 選択中セグメント・プライマリ CTA ボタン |
| `CarbonDarkSolid` | `#171A20` | 権限画面・待機背景の不透明ダークサーフェス |
| `CarbonDarkSurface` | `#B8171A20`（約 72% 不透明） | プレビュー上に浮かぶメイン HUD パネル背景 |
| `CarbonDarkSubtle` | `#8C171A20`（約 55% 不透明） | ステータスバッジ等の軽量オーバーレイ背景 |
| `PureWhite` | `#FFFFFF` | プライマリテキスト・アクティブアイコン |
| `PaleSilver` | `#D0D1D2` | 非選択ラベル・補助テキスト |
| `SilverFog` | `#8E8E8E` | セクションキャプション・無効状態の文字 |
| `SegmentIdle` | `#1EFFFFFF` | 非選択セグメントの背景 |
| `SegmentDisabled` | `#0DFFFFFF` | 非対応設定（例: 端末未対応 60fps）の背景 |
| `HairlineDivider` | `#24FFFFFF` | セクション区切りの極細ディバイダ |

---

## 3. タイポグラフィ（`YoriTextStyles`）

- **フォントファミリー**: `FontFamily.SansSerif`（OS 標準の視認性の高いサンセリフ体）
- **ウェイト規律**: `FontWeight.Normal`（400）と `FontWeight.Medium`（500）の 2 段階に統一し、過度な太字・斜体・強制大文字変換を避けます。
- **等幅数字（`tabular-nums`）**: FPS・解像度・ビットレート・ライブテレメトリ等の数値表示には `fontFeatureSettings = "tnum"` を必ず適用し、数値変化時の横揺れを防ぎます。

| スタイル名 | サイズ / 行高 | ウェイト | `tnum` | 主な用途 |
| --- | --- | --- | --- | --- |
| `ControlLabel` | `14.sp` / `17.sp` | Medium (500) | あり | 解像度・FPS・ビットレート・レンズ切替ボタン |
| `SectionCaption` | `11.sp` / `14.sp` | Normal (400) | なし | コントロール群の見出しラベル |
| `StatusPrimary` | `13.sp` / `16.sp` | Medium (500) | なし | 接続状態（接続中 / 待機中） |
| `TelemetryNumeric` | `13.sp` / `16.sp` | Normal (400) | あり | 実測解像度・FPS・ビットレート表示 |
| `PermissionTitle` | `24.sp` / `30.sp` | Medium (500) | なし | カメラ権限リクエスト画面タイトル |
| `PermissionBody` | `14.sp` / `20.sp` | Normal (400) | なし | 権限説明・案内本文 |

---

## 4. シェイプ・余白・タップ領域

- **角丸（`YoriShapes`）**:
  - 操作ボタン・セグメント: `RoundedCornerShape(4.dp)`
  - ステータスバッジ: `RoundedCornerShape(4.dp)`
  - 外側フローティング HUD コンテナ: `RoundedCornerShape(12.dp)`
- **最小タップ領域**: すべてのインタラクティブ要素は **`48.dp × 48.dp`** 以上（`Modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)`）を確保します。
- **セーフエリア配慮**: `WindowInsets`（`safeDrawing` / `navigationBarsPadding` / `displayCutoutPadding`）を適用し、ノッチ・パンチホール・ジェスチャーバーとの重なりを防ぎます。

---

## 5. アダプティブレイアウト（縦画面 / 横画面）

- **縦画面（Portrait）**:
  - 上部に控えめなステータスバッジ、下部に横並びの **下部操作バー（Bottom HUD）** を配置します。
- **横画面（Landscape）**:
  - プレビュー領域の横幅を最大限確保するため、右端に縦並びの **右サイドレール（Right Side Rail）** を配置します。
- **画面スリープ抑止**:
  - アクティブなプレビュー・配信中は `FLAG_KEEP_SCREEN_ON` 相当で画面消灯を防ぎます。

---

## 6. モーション（`YoriMotion`）

| 遷移 | 時間 | イージング | 用途 |
| --- | --- | --- | --- |
| HUD 表示（Enter） | `330 ms` | `CubicBezierEasing(0.5f, 0f, 0f, 0.75f)` | 没入モード解除・HUD フェードイン |
| HUD 非表示（Exit） | `220 ms` | `CubicBezierEasing(0.23f, 1f, 0.32f, 1f)` | 没入モード移行・素早いフェードアウト |
| 押下フィードバック | `140 ms` | `CubicBezierEasing(0.23f, 1f, 0.32f, 1f)` | ボタン押下時の控えめなスケール応答（`0.97`） |
| 状態色遷移 | `200 ms` | 標準遷移 | アクティブ／非アクティブの背景・文字色切替 |

---

## 7. アプリアイコン & 待機ロゴ

- 共通モチーフは **暗い円形カメラハウジング（`#171A20`）＋白い二重レンズリング＋中央アクセント（`#3E6AE1`）** で統一しています。
- Android（Adaptive Icon ベクター + API 24–25 向け `mipmap-*.webp`）、PC GUI / トレイアイコン（`assets/yoricamera-256.png` / `assets/yoricamera.ico`）、仮想カメラの待機画面（`pc/src/standby.zig` / `win/src/standby_logo.h`）すべてで同一のビジュアル言語を維持します。
