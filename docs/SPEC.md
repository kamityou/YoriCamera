# YoriCamera 仕様書（SPEC）

## 1. プロジェクト概要・目的

**YoriCamera** は、Android スマートフォンを **USB デバッグ（ADB）経由** で Linux / Windows 11 PC の仮想 Web カメラとして利用するための、完全無料・透かしなし自作アプリである。

- **接続方式**: USB デバッグ（ADB ポートフォワーディング + Android `LocalServerSocket`）
- **プライバシー・権限最小化**:
  - 映像ストリーム（`yoricamera_video`）およびリモート制御（`yoricamera_ctrl`）は **完全にローカル USB ADB 完結** とし、Android 側に `INTERNET` 権限を要求しない。
  - PC デスクトップ GUI の任意機能（GitHub Releases の更新確認・Google 公式 Platform-Tools の自動取得）のみ、ユーザー操作または明示設定時に HTTPS 通信を行う。
- **低遅延・高信頼性**: ハードウェア H.264 エンコード（`MediaCodec`）＋低遅延デコード（Linux: `libavcodec` / Windows 11: Microsoft H.264 MFT）＋自動再接続・暗転なしリサイズにより、日常的な通話・配信で実用的な遅延と安定性を実現する。

---

## 2. スコープ構成（MVP 基盤 & 現行実装）

### 実装済み機能（v0.2.3 時点）
- **Android アプリ（`android/`）**:
  - `Camera2` によるプレビュー表示および `MediaCodec`（H.264 / `video/avc`）へのゼロコピー Surface 入力
  - `LocalServerSocket("yoricamera_video")` での映像パケット配信および `LocalServerSocket("yoricamera_ctrl")` での双方向 NDJSON リモート制御（`docs/protocol.md` 準拠、接続元 UID 検証付き）
  - 全面プレビュー ＋ ワンタップ没入モード、縦画面・横画面アダプティブレイアウト
  - 操作項目（解像度 `720p`/`1080p`、FPS `30`/`60`、ビットレート `2`/`4`/`8` Mbps、レンズ `前面`/`背面`/`広角`）
  - 60fps モード自動判定（`Camera2` `HIGH_SPEED` 58–62fps / MediaTek `hfpsMode=[1]` / 通常 `30fps` への安全フォールバック）
  - 再接続時の SPS/PPS 再送および即時キーフレーム（IDR）要求
- **Linux PC CLI（`pc/`）**:
  - Zig `0.17.1` 製 CLI（外部公式 `translate-c`・`libavcodec` / `libavutil` / `libswscale`）
  - 起動時・再接続時の `adb forward` 自動実行と自動再接続
  - `v4l2loopback`（既定 `/dev/video10`、`V4L2_PIX_FMT_YUV420`、`exclusive_caps=1`）への出力、待機中ロゴフレーム送出、コンシューマ接続中の動的リサイズ／レターボックス
  - GUI 連携用プレビュー Unix ソケット（`--preview-socket`）および NDJSON ステータス出力（`--status-json`）
- **Windows 11 仮想カメラ COM DLL + CLI（`win/`）**:
  - Zig `0.17.1` + Windows 11 `MFCreateVirtualCamera` / Microsoft H.264 MFT（サードパーティ製ドライバ・FFmpeg DLL 不要）
  - 既定メディアタイプ `1920×1080 @ 60fps`（NV12、`1080p30`/`720p60`/`720p30`/`RGB32` 対応）、待機中ロゴフレーム表示
- **PC ネイティブ GUI & パッケージング（`desktop/`, `desktop/installer/`, `packaging/`）**:
  - Rust + `iced` 0.14 製の Linux / Windows 11 共通 GUI（ライブプレビュー、`yoricamera_ctrl` リモート操作、トレイ常駐、USB 自動配信、ADB 自動セットアップ、SHA-256 検証付きアップデーター）
  - Windows 11 単一 `.exe` SFX インストーラー、Debian 13 / Ubuntu 24.04 `.deb`（GitHub Actions 自動生成）、Arch / CachyOS `PKGBUILD`

### スコープ外（現時点で非実装）
- 背景ぼかし（将来候補: PC 側 ONNX Runtime、または Android 側 ML Kit / MediaPipe）
- マイク音声の転送
- macOS / Windows 10 対応
- 露出・フォーカス・ホワイトバランス等の細かいマニュアル制御 UI

---

## 3. システム構成

```mermaid
flowchart LR
    subgraph Android["Android (Kotlin / Compose, minSdk 24)"]
        CAM["Camera2 API"] -->|"Surface (Zero-copy)"| ENC["MediaCodec H.264<br/>COLOR_FormatSurface"]
        ENC -->|"Annex-B NAL + 14B Header"| SOCK["LocalServerSocket<br/>yoricamera_video"]
        CTRL["ControlSocketServer<br/>yoricamera_ctrl"]
    end

    SOCK -->|"USB ADB forward<br/>tcp:12345 -> localabstract:yoricamera_video"| BACKEND
    CTRL <-->|"USB ADB forward<br/>tcp:12346 -> localabstract:yoricamera_ctrl"| GUI

    subgraph PC["PC (Linux: Zig pc/ + v4l2loopback / Windows 11: Zig win/ + MF Virtual Camera)"]
        BACKEND["CLI Backend<br/>Decode / Rotate / Standby Logo"] --> VCAM["Virtual Webcam<br/>/dev/video10 or MF FrameServer"]
        BACKEND -->|"Preview IPC + NDJSON"| GUI["Desktop GUI<br/>Rust + iced 0.14"]
    end

    VCAM --> APPS["OBS / Discord / Browser 等"]
```

---

## 4. Android アプリ仕様（`android/`）

### 4.1 技術基盤
- **言語 / UI**: Kotlin 2.x + Jetpack Compose（Compose BOM）
- **minSdk**: `24`（Android 7.0+）
- **必須権限**: `android.permission.CAMERA` のみ（`INTERNET` 権限はマニフェストに含めない）
- **ソケットアクセス制御**: `LocalServerSocket` で受け付けた接続は `peerCredentials.uid` を検証し、`adbd`（`SHELL_UID`）・`root`・自プロセス以外からの接続を拒否する
- **画面スリープ抑止**: アクティブ配信・プレビュー中は `FLAG_KEEP_SCREEN_ON` 相当で画面消灯を防ぐ

### 4.2 カメラ & エンコード要件
- **カメラ API**: `Camera2`
  - レンズ列挙時に前面・背面（標準）・背面広角（物理または論理広角ズームが利用可能な場合）を判別して切替対象として提示する
  - プレビュー用 Surface と `MediaCodec.createInputSurface()` の 2 出力を同一 `CameraCaptureSession` へ接続する
- **エンコーダ設定（`MediaCodec` / `video/avc`）**:
  - `COLOR_FormatSurface`
  - `KEY_I_FRAME_INTERVAL = 1`
  - `KEY_LATENCY = 0`（API 26+ ガード）
  - `KEY_MAX_B_FRAMES = 0`（API 29+ ガード）
  - 解像度・FPS・ビットレート変更時はエンコーダおよびセッションを安全に再構成し、新しい SPS/PPS とキーフレームを送出する

### 4.3 UI / 縦横レイアウト仕様
デザイン指針の詳細は [`DESIGN.md`](../DESIGN.md) に従う。

1. **全面プレビュー ＋ 没入モード**
   - 画面全体（Edge-to-Edge）にカメラのライブプレビューを表示し、ワンタップで操作 HUD をフェードアウト／フェードインする。
2. **縦・横アダプティブレイアウト**
   - **縦画面（Portrait）**: 下部操作バー（セーフエリア配慮）。
   - **横画面（Landscape）**: 右サイドレール（ノッチ・システムバー配慮）。
3. **操作項目**
   - **解像度**: `720p (1280×720)` / `1080p (1920×1080)`
   - **FPS**: `30` / `60` fps（選択中レンズ・解像度でサポートされる範囲のみ有効化）
   - **ビットレート**: `2` / `4` / `8` Mbps プリセット
   - **レンズ**: `前面` / `背面` / `広角`（対応端末のみ表示）
4. **Compose UI 品質基準**
   - すべての操作ボタンは最小タップ領域 **`48.dp × 48.dp`** 以上を確保する。
   - 解像度・FPS・ビットレート等の数値表示には等幅数字（`fontFeatureSettings = "tnum"`）を適用する。

---

## 5. PC バックエンド CLI & デスクトップ GUI 仕様

### 5.1 Linux PC CLI（`pc/`）
- **言語 / 構成**: Zig `0.17.1` + 外部公式 `translate-c`（`build.zig.zon`）+ `libavcodec` / `libavutil` / `libswscale`
- **仮想カメラ出力**: `v4l2loopback`（`V4L2_PIX_FMT_YUV420`, `exclusive_caps=1`）
- **配布ビルド**: `-Doptimize=ReleaseFast -Dcpu=baseline`（ストリップ有効）で全 x86_64 CPU 互換とする。
- **CLI オプション**:
  ```text
  yoricamera [options]
    --device <path>          出力先 V4L2 デバイス（既定: /dev/video10）
    --port <num>             ADB forward 用ローカル TCP ポート（既定: 12345）
    --serial <id>            複数端末接続時の ADB デバイスシリアル
    --preview-socket <path>  GUI プレビュー送出用 Unix ソケットパス
    --status-json            GUI 連携用 NDJSON ステータスを stdout へ出力
    --verbose, -v            デバッグログ表示
    --no-adb                 adb forward を省略して 127.0.0.1:<port> へ直接接続
    --help, -h               ヘルプ表示
  ```

### 5.2 Windows 11 CLI & COM DLL（`win/`）
- **言語 / 構成**: Zig `0.17.1` + C++20 COM DLL（`YoriCameraVcam.dll`）+ Microsoft H.264 MFT デコーダ + `MFCreateVirtualCamera`
- **IPC**: 名前付きパイプ `\\.\pipe\YoriCameraVideo` で `yoricamera.exe` から Session 0 の `FrameServer` へ NV12 フレームを転送（通常ユーザー権限で配信可能）。
- **CLI オプション**:
  ```text
  yoricamera.exe [options]
    -p, --port <PORT>       ADB forward 用ローカル TCP ポート（既定: 12345）
    -s, --serial <SERIAL>   ADB デバイスシリアル
        --width <W>         出力キャンバス幅（偶数 >= 160、既定: 1920）
        --height <H>        出力キャンバス高さ（偶数 >= 120、既定: 1080）
        --name <NAME>       仮想カメラ表示名（既定: YoriCamera）
        --adb <PATH>        adb.exe の明示パス（既定: 自動検出）
        --no-adb            adb forward を省略
        --all-users         全ユーザー向け仮想カメラ登録（要管理者権限）
        --status-json       GUI 連携用 NDJSON ステータスを stdout へ出力
    -v, --verbose           FPS・パケット診断ログ表示
    -h, --help              ヘルプ表示
  ```

### 5.3 PC ネイティブ GUI（`desktop/`）
- **言語 / UI**: Rust（edition 2024）+ `iced` 0.14
- **責務**:
  - 配信バックエンド（`yoricamera` / `yoricamera.exe`）の起動・監視・異常終了検知
  - プレビュー IPC 受信およびシステムトレイ常駐
  - `yoricamera_ctrl` 経由のスマホカメラリモート操作
  - ユーザー操作時または明示有効化時のみの GitHub Releases 更新確認（SHA-256 必須検証）および Google Platform-Tools 自動取得
