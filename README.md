# YoriCamera

Android スマートフォンを **USB デバッグ（ADB）経由** で Linux PC の仮想 Web カメラ（`v4l2loopback`）として利用する、完全無料・透かしなし・オフライン完結のカメラアプリです。

- **プライバシー重視**: Android 側は `LocalServerSocket("yoricamera_video")` のみを使用し、`INTERNET` 権限を一切要求しません。
- **低遅延パイプライン**: `Camera2` → `MediaCodec`（H.264 ゼロコピー Surface）→ USB ADB → `libavcodec`（`AV_CODEC_FLAG_LOW_DELAY`）→ `v4l2loopback`（`V4L2_PIX_FMT_YUV420`）。
- **堅牢な自動復帰**: PC CLI が起動・再接続時に自動で `adb forward` を実行し、ケーブル抜き差しやアプリ再起動・OBS/Discord 接続中の再接続から自動復帰します。

---

## 構成

- [`android/`](android/) — Android アプリ（Kotlin 2.x / Jetpack Compose / `minSdk = 24`）
- [`pc/`](pc/) — Linux PC CLI（Zig `0.17.1` + 外部公式 `translate-c` + `libavcodec`/`libavutil`/`libswscale`）
- [`docs/SPEC.md`](docs/SPEC.md) — 要件・MVP 範囲・UI レイアウト仕様
- [`docs/protocol.md`](docs/protocol.md) — 通信プロトコル仕様（Single Source of Truth）
- [`DESIGN.md`](DESIGN.md) — Android UI デザインシステム

---

## クイックスタート（Linux / CachyOS）

### 1. 仮想カメラ（`v4l2loopback`）の準備
手動ロードする場合:
```bash
pkexec modprobe v4l2loopback video_nr=10 card_label="YoriCamera" exclusive_caps=1
```
OS 起動時に自動ロードする場合:
- `/etc/modules-load.d/yoricamera.conf` に `v4l2loopback`
- `/etc/modprobe.d/yoricamera.conf` に `options v4l2loopback video_nr=10 card_label="YoriCamera" exclusive_caps=1`

### 2. PC CLI のビルド・配置（Zig 0.17.1）
```bash
cd pc
zig build test
zig build -Doptimize=ReleaseFast
ln -sfn "$PWD/zig-out/bin/yoricamera" ~/.local/bin/yoricamera
```

### 3. Android アプリのビルド・インストール
```bash
cd android
./gradlew testDebugUnitTest assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

### 4. 配信開始
1. Android を USB デバッグ有効で PC に接続し、**YoriCamera** アプリを起動します。
2. PC 側で CLI を起動したままにします:
   ```bash
   yoricamera --device /dev/video10 --port 12345 --verbose
   ```
3. OBS Studio / Discord / ブラウザ等でカメラデバイス **"YoriCamera"**（`/dev/video10`）を選択します。単体プレビュー確認は以下でも行えます:
   ```bash
   ffplay -fflags nobuffer -flags low_delay -f v4l2 -i /dev/video10
   ```

---

## CLI オプション

```text
yoricamera [options]
  --device <path>     出力先 V4L2 デバイス（既定: /dev/video10）
  --port <num>        ADB forward 用のローカル TCP ポート（既定: 12345）
  --serial <id>       複数端末接続時の ADB デバイスシリアル
  --verbose, -v       デバッグログ（フレーム・回転・再接続詳細）を表示
  --no-adb            `adb forward` を省略し 127.0.0.1:<port> へ直接接続（テスト用）
  --help, -h          ヘルプ表示
```

---

## トラブルシューティング

- **`ffplay` で `Not a video capture device` が出る／OBS・Discord に表示されない**  
  `exclusive_caps=1` の仕様上、`yoricamera` CLI が起動してフレーム出力を開始するまでキャプチャデバイスとして公開されません。先に `yoricamera` を起動してからアプリ側のカメラ一覧を開き直してください。
- **OBS / Discord で映像を表示したまま解像度や縦横向きを変更した場合**  
  `v4l2loopback` はコンシューマ接続中にネイティブ解像度を変更できないため、`yoricamera` が自動的に現在キャンバスへリアルタイム拡大縮小（縦横切替時はアスペクト比維持のレターボックス／ピラーボックス）して配信を途切れさせずに継続します。ネイティブ解像度自体を切り替えたい場合は、コンシューマ側を閉じた状態で解像度・向きを変更してください。
