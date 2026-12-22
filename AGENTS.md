---
description: YoriCamera リポジトリ全体の開発規約・技術スタック・UI読み替えルール・プロトコル同期規約
---

# YoriCamera — Agent Rules

YoriCamera は、Android スマートフォンを **USB デバッグ（ADB）経由** で Linux PC の仮想 Web カメラ（`v4l2loopback`）として利用する、完全無料・透かしなしの自作アプリです。

## 1. プロジェクト構成

```text
YoriCamera/
├── AGENTS.md                  # 本ファイル（全体ルール）
├── DESIGN.md                  # Android UI デザインシステム（Tesla ベース + Compose 固有規約）
├── docs/
│   ├── SPEC.md                # 要件定義・MVP 範囲・UI レイアウト仕様
│   └── protocol.md            # 通信プロトコル仕様（Single Source of Truth）
├── .agents/skills/            # Antigravity 用スキル群（外部 + 自作）
├── android/                   # Android アプリ（Kotlin + Jetpack Compose）
└── pc/                        # Linux PC CLI（Zig 0.17.x）
```

## 2. 確定技術スタックと厳守事項

### Android 側（`android/`）
- **言語 / UI**: Kotlin 2.x（AGP 対応の最新安定版） + 最新 Jetpack Compose
- **minSdk**: **`24`（Android 7.0+）**
  - 最新 Jetpack Compose（1.13+）および将来の `ACameraManager`（NDK）/ MediaPipe 拡張のため `24` 固定。23 以下へ下げない。
- **カメラ / エンコード**: `Camera2` → `MediaCodec`（`video/avc` / H.264、`COLOR_FormatSurface`、`createInputSurface()`）
  - 低遅延設定を必ず適用し、API レベルガードを省略しない:
    - `KEY_I_FRAME_INTERVAL = 1`
    - `KEY_LATENCY = 0`（**`Build.VERSION.SDK_INT >= Build.VERSION_CODES.O`（API 26+）でガード**）
    - `KEY_MAX_B_FRAMES = 0`（**`Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q`（API 29+）でガード**）
- **通信**: `LocalServerSocket("yoricamera_video")` を使用し、**`INTERNET` 権限は要求しない**。
- **再接続復帰**: クライアント接続時に最新の SPS/PPS（`CONFIG` パケット）を再送し、`PARAMETER_KEY_REQUEST_SYNC_FRAME` で即座にキーフレーム（IDR）を要求する。

### Linux PC 側（`pc/`）
- **言語**: **Zig 0.17.x（0.17.1 基準）**
  - Zig コードを新規作成・編集する前は、必ず `.agents/skills/zig-017/SKILL.md` を参照すること。
  - 組み込みの `@cImport` / `@cInclude` は廃止済み。外部公式パッケージ `translate-c` を `build.zig.zon` に追加し、`build.zig`（`b.createModule` + `.root_module`）経由で `src/c.h` を `@import("c")` する。
  - `std.Io` / `std.process.Init` など Zig 0.16/0.17 世代の最新 API のみを使用し、Zig 0.13〜0.15 の旧構文を書かない。
- **デコード / 仮想カメラ出力**:
  - `libavcodec` + `libavutil` + `libswscale` をリンク（`AV_CODEC_FLAG_LOW_DELAY` を有効化し、必要時のみ `yuv420p` 変換）。
  - `v4l2loopback` デバイス（既定: `/dev/video10`、`exclusive_caps=1`、`V4L2_PIX_FMT_YUV420`）へフレームを書き出す。
- **形態 / UX**:
  - MVP は **シンプルな CLI のみ**（GUI / TUI は作らない）。
  - 起動時および再接続時に CLI が自動で `adb forward` を実行し、ケーブル抜けや一時切断から自動再接続する。

## 3. プロトコル同期ルール（Single Source of Truth）

- 通信仕様の正本は常に `docs/protocol.md` とする。
- ソケット名・ヘッダー構造（14 バイト Big Endian）・フラグビット・`rotation` 値・再接続シーケンスを変更する場合は、**先に `docs/protocol.md` を更新し、同じ作業単位で `android/`（送信側）と `pc/`（受信側）の両方を同期更新する**こと。
- 将来のリモート制御は別ソケット `yoricamera_ctrl` に分離し、`yoricamera_video` ストリームへ制御メッセージを混在させない。

## 4. Android UI / デザイン規約と外部スキルの読み替え

- UI 実装時は必ず `DESIGN.md` と `docs/SPEC.md` に従うこと。
- `.agents/skills/` 配下の外部デザイン系スキル（`impeccable`、`emil-design-eng`、`animate` 等）に含まれる **CSS / HTML / React / Framer Motion 向けの記述は、すべて Jetpack Compose に読み替えて適用する**:
  - CSS layout / styling → `Modifier`（`padding`, `background`, `clip`, `border`, `alpha`, `windowInsetsPadding` 等）
  - CSS transitions / keyframes / spring → `animateFloatAsState`, `animateDpAsState`, `animateColorAsState`, `AnimatedVisibility`, `spring`, `tween`
  - `tabular-nums` → `TextStyle(fontFeatureSettings = "tnum")`
  - タップターゲット → 最小 `48.dp × 48.dp`（`Modifier.defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)`）
- UI の主役はカメラの全面ライブプレビューとする。過剰な装飾・影・不要な設定項目を増やさない。

## 5. MVP スコープ外（実装禁止）

明示的な指示がない限り、以下は MVP に含めないこと:
- 背景ぼかし（ONNX Runtime / ML Kit / MediaPipe 等）
- マイク音声のキャプチャ・送信
- PC 側の GUI / TUI
- 露出・フォーカス・ホワイトバランス等の細かいマニュアル制御 UI

## 6. 検証手順

- Linux PC 側での `v4l2loopback` ロード、`adb forward` 疎通、ケーブル抜き差し再接続の検証を行う際は、`.agents/skills/adb-v4l2-verify/SKILL.md` の手順に従うこと。

## 7. 特権コマンド（root 権限）の実行ルール

- パッケージ導入（`pacman -S`）やカーネルモジュール操作（`modprobe v4l2loopback`）など root 権限が必要な操作では、ユーザーへ手動実行を依頼して止めるのではなく、エージェント側から **`pkexec`**（デスクトップの Polkit 認証ダイアログ）を使って実行し、GUI プロンプト上でユーザーの承認・パスワード入力を求めること（対話端末の `sudo` はパネルからパスワード入力できないため使用しない）。
