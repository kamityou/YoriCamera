# YoriCamera 仕様書（SPEC）

## 1. プロジェクト概要・目的

**YoriCamera** は、Android スマートフォンを Linux PC の Web カメラとして利用するための完全無料・透かしなし自作アプリである。

- **接続方式**: USB デバッグ（ADB ポートフォワーディング + Android `LocalServerSocket`）
- **プライバシー・権限最小化**: ネットワーク通信を一切行わず、Android 側に `INTERNET` 権限を要求しない
- **低遅延・高信頼性**: ハードウェア H.264 エンコード（`MediaCodec`）＋ 低遅延デコード（`libavcodec`）＋ 自動再接続により、日常的な通話・配信で実用的な遅延と安定性を実現する

---

## 2. MVP スコープ

### 対象（MVP に含める）
- Android 側:
  - `Camera2` によるプレビュー表示および `MediaCodec`（H.264 / `video/avc`）へのゼロコピー Surface 入力
  - `LocalServerSocket("yoricamera_video")` での映像パケット配信（`docs/protocol.md` 準拠）
  - 全面プレビュー ＋ ワンタップ没入モード（操作 UI の表示/非表示切替）
  - 縦画面・横画面の両対応レイアウト
  - 厳選された操作項目（解像度・FPS・ビットレート・レンズ切替）
  - 再接続時の SPS/PPS 再送および即時キーフレーム要求
- Linux PC 側:
  - Zig 0.17.x 製シンプル CLI
  - 起動時・再接続時の `adb forward` 自動実行
  - H.264 低遅延デコード（`libavcodec`）および必要時のみの `yuv420p` 変換（`libswscale`）
  - `v4l2loopback`（例: `/dev/video10`、`V4L2_PIX_FMT_YUV420`）へのフレーム出力
  - ケーブル抜け・一時切断・Android アプリ再起動からの自動再接続

### 対象外（MVP では実装しない）
- 背景ぼかし（将来: PC 側 ONNX Runtime、または Android 側 ML Kit / MediaPipe）
- マイク音声の転送
- PC 側の GUI / TUI
- 露出・フォーカス・ホワイトバランス等の細かいマニュアル制御 UI
- PC 側からのリモート設定操作（将来: `yoricamera_ctrl` ソケットで分離実装）

---

## 3. システム構成

```mermaid
flowchart LR
    subgraph Android["Android (Kotlin / Compose, minSdk 24)"]
        CAM["Camera2 API"] -->|"Surface (Zero-copy)"| ENC["MediaCodec H.264<br/>COLOR_FormatSurface"]
        ENC -->|"Annex-B NAL + 14B Header"| SOCK["LocalServerSocket<br/>yoricamera_video"]
    end

    SOCK -->|"USB ADB forward<br/>tcp:12345 -> localabstract:yoricamera_video"| CLI

    subgraph LinuxPC["Linux PC (Zig 0.17.1 CLI)"]
        CLI["TCP Receiver &<br/>Auto-Reconnect"] -->|"H.264 Annex-B"| DEC["libavcodec<br/>AV_CODEC_FLAG_LOW_DELAY"]
        DEC -->|"必要時のみ変換/回転"| SWS["libswscale<br/>yuv420p"]
        SWS -->|"write() V4L2_PIX_FMT_YUV420"| V4L2["v4l2loopback<br/>/dev/video10"]
    end

    V4L2 --> APPS["OBS / Zoom / Browser 等"]
```

---

## 4. Android アプリ仕様（`android/`）

### 4.1 技術基盤
- **言語 / UI**: Kotlin 2.x（AGP 対応最新安定版） + 最新 Jetpack Compose
- **minSdk**: `24`（Android 7.0+）
- **必須権限**: `android.permission.CAMERA` のみ（`INTERNET` 権限はマニフェストに含めない）
- **画面スリープ抑止**: アクティブ配信・プレビュー中は `FLAG_KEEP_SCREEN_ON` 相当で画面消灯を防ぐ

### 4.2 カメラ & エンコード要件
- **カメラ API**: `Camera2`
  - レンズ列挙時に前面・背面（標準）・背面広角（利用可能な場合）を判別し、切替対象として提示する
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
   - 画面全体（Edge-to-Edge）にカメラのライブプレビューを表示する。
   - プレビュー領域の **ワンタップ** で操作 UI（操作盤・ステータスバー）を滑らかにフェードアウト／フェードインし、没入モードを切り替えられる（配信は継続）。
   - 配信状態インジケータ（接続中 / 待機中）は最小限のサイズで控えめに表示し、没入モード時は非表示（または極小ドットのみ）とする。
2. **縦・横アダプティブレイアウト**
   - **縦画面（Portrait）**: 下部に横並びの **下部操作バー** を配置（セーフエリア / `navigationBarsPadding` 考慮）。
   - **横画面（Landscape）**: 右端に縦並びの **右サイドレール** を配置（カメラノッチ・システムバーの `displayCutout` / `systemBarsPadding` 考慮）。
3. **MVP 操作盤の厳選項目**
   - **解像度切替**: 例 `720p (1280×720)` / `1080p (1920×1080)`（端末サポート範囲にフォールバック）
   - **FPS 切替**: 例 `30` / `60` fps（選択中レンズ・解像度でサポートされる範囲のみ有効化）
   - **ビットレート切替**: 例 `2` / `4` / `8` Mbps プリセット
   - **レンズ切替**: `前面` / `背面` / `広角`（広角は端末に物理または論理広角カメラがある場合のみ表示）
4. **Compose UI 品質基準**
   - すべての操作ボタンは最小タップ領域 **`48.dp × 48.dp`** 以上を確保する。
   - 解像度・FPS・ビットレート等の数値表示には等幅数字（`fontFeatureSettings = "tnum"`）を適用し、数値変化時のガタつきを防ぐ。

---

## 5. Linux PC CLI 仕様（`pc/`）

### 5.1 技術基盤
- **言語**: Zig 0.17.x（0.17.1 基準）
- **C 連携**: 外部公式パッケージ `translate-c`（`build.zig.zon` 経由）で `src/c.h` を `@import("c")`
- **ライブラリ**: `libavcodec`, `libavutil`, `libswscale`（システムライブラリをリンク）
- **仮想カメラ出力**: Linux `v4l2loopback`（`V4L2_PIX_FMT_YUV420`, `exclusive_caps=1` 前提）

### 5.2 CLI インターフェース案（MVP）
```text
yoricamera [options]
  --device <path>     出力先 V4L2 デバイス（既定: /dev/video10）
  --port <num>        ADB forward 用のローカル TCP ポート（既定: 12345）
  --serial <id>       複数端末接続時の ADB デバイスシリアル（省略時は単一接続端末）
  --verbose           デバッグログ（フレーム・回転・再接続詳細）を表示
  --help              ヘルプ表示
```

### 5.3 接続・デコード・出力フロー
1. **ADB 自動転送**: 起動時に `adb [-s <serial>] forward tcp:<port> localabstract:yoricamera_video` を自動実行する。
2. **TCP 接続 & パケット受信**: `127.0.0.1:<port>` に接続し、`docs/protocol.md` の 14 バイトヘッダー＋ペイロードを正確に読み出す。
3. **低遅延デコード**:
   - `AVCodecContext` に `AV_CODEC_FLAG_LOW_DELAY` を設定する。
   - 接続直後は有効な `CONFIG`（SPS/PPS）と `KEYFRAME` を受け取ってからデコードを開始し、破損フレーム出力を防ぐ。
4. **フォーマット変換・回転・V4L2 出力**:
   - デコード出力がすでに `AV_PIX_FMT_YUV420P` かつ回転 `0°` でストライドが密（packed）な場合は不要な変換を避ける。
   - ピクセルフォーマットが異なる場合は `libswscale` で `AV_PIX_FMT_YUV420P` へ変換する。
   - `rotation` ヘッダー（`0/1/2/3`）に応じて、必要時は YUV420P プレーン単位で 90°/180°/270° 回転を適用して正立映像として出力する。
   - 初回フレーム受信時および解像度／向き変化時に `VIDIOC_S_FMT` で `v4l2loopback` の出力サイズと `V4L2_PIX_FMT_YUV420` を設定・更新する。
5. **自動再接続**:
   - USB ケーブル抜け、`adb` 切断、ソケット EOF、不正ヘッダー検出時はデコーダ／TCP ソケットを安全に解放し、指数バックオフまたは一定間隔（例: 1 秒）で `adb forward` 実行から接続リトライを継続する。
   - `SIGINT` / `SIGTERM` 受信時はリソースを解放してクリーンに終了する。
