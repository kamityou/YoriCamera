# YoriCamera

Android スマートフォンを **USB デバッグ（ADB）経由** で Linux PC（`v4l2loopback`）および Windows 11 PC（Media Foundation ネイティブ仮想カメラ）の仮想 Web カメラとして利用する、完全無料・透かしなし・オフライン完結のカメラアプリです。

- **プライバシー重視**: Android 側は `LocalServerSocket("yoricamera_video")` のみを使用し、`INTERNET` 権限を一切要求しません。
- **低遅延パイプライン**:
  - **Linux**: `Camera2` → `MediaCodec`（H.264 ゼロコピー Surface）→ USB ADB → `libavcodec`（`AV_CODEC_FLAG_LOW_DELAY`）→ `v4l2loopback`（`V4L2_PIX_FMT_YUV420`）
  - **Windows 11**: `Camera2` → `MediaCodec` → USB ADB → Windows 標準 `CLSID_MSH264DecoderMFT`（低遅延 NV12 デコード・外部 FFmpeg 不要）→ `MFCreateVirtualCamera` / Windows FrameServer（OBS / Discord / Windows カメラ / ブラウザ全対応・ドライバ不要）
- **堅牢な自動復帰**: PC CLI が起動・再接続時に自動で `adb forward` を実行し、ケーブル抜き差しやアプリ再起動・OBS/Discord 接続中の再接続・解像度/レンズ切替から暗転なしで自動復帰します。

---

## 構成

- [`android/`](android/) — Android アプリ（Kotlin 2.x / Jetpack Compose / `minSdk = 24`）
- [`pc/`](pc/) — Linux PC CLI（Zig `0.17.1` + 外部公式 `translate-c` + `libavcodec`/`libavutil`/`libswscale`）
- [`win/`](win/) — Windows 11 仮想カメラ COM DLL + CLI（Zig `0.17.1` + Windows 11 `MFCreateVirtualCamera` + 標準 H.264 MFT・外部 DLL 不要）
- [`desktop/`](desktop/) — PC ネイティブ GUI アプリ（Rust + `iced` 0.14 / Linux & Windows 11 共通・ライブプレビュー・トレイ常駐・USB 自動接続・リモート操作 `yoricamera_ctrl`）
- [`docs/SPEC.md`](docs/SPEC.md) — 要件・MVP 範囲・UI レイアウト仕様
- [`docs/protocol.md`](docs/protocol.md) — 通信プロトコル仕様（Single Source of Truth）
- [`DESIGN.md`](DESIGN.md) — Android UI デザインシステム

---

## クイックスタート（Linux）

> **補足**: `pc/` バイナリはシステムの FFmpeg 共有ライブラリ（`libavcodec` 等）および `glibc` に動的リンクされるため、ディストリビューション（Arch 系 / Debian 系）ごとに実機上でビルドしてください。Android アプリ（APK）は共通でそのまま使えます。

### 1. 依存パッケージと Zig `0.17.1` の導入

#### Arch / CachyOS 系
```bash
sudo pacman -S zig ffmpeg android-tools v4l-utils
```
※ CachyOS（`linux-cachyos`）は `v4l2loopback` がカーネル標準同梱です。通常の Arch Linux の場合は `v4l2loopback-dkms` と対応カーネルヘッダ（例: `linux-headers`）も導入してください。

#### Debian 13 (Trixie) / Ubuntu 24.04+ 系（実機検証済み）
```bash
sudo apt update
sudo apt install -y \
  git pkg-config adb android-sdk-platform-tools-common \
  v4l2loopback-dkms v4l-utils linux-headers-$(uname -r) \
  libavcodec-dev libavutil-dev libswscale-dev ffmpeg xz-utils
```
Zig `0.17.1` は公式ビルドを展開して `PATH` に通します:
```bash
curl -fLO https://ziglang.org/download/0.17.1/zig-x86_64-linux-0.17.1.tar.xz
tar -xf zig-x86_64-linux-0.17.1.tar.xz
mkdir -p ~/.local/opt
mv zig-x86_64-linux-0.17.1 ~/.local/opt/zig-0.17.1
sudo ln -sfn "$HOME/.local/opt/zig-0.17.1/zig" /usr/local/bin/zig
zig version
```
- **Secure Boot が有効な場合**: `v4l2loopback-dkms` のロードには MOK 登録または Secure Boot 無効化が必要です。
- **権限エラーが出る場合**: `sudo usermod -aG video,plugdev "$USER"` を実行して再ログインしてください。

### 2. 仮想カメラ（`v4l2loopback`）の準備（Arch / Debian 共通）
手動ロードする場合:
```bash
sudo modprobe v4l2loopback video_nr=10 card_label="YoriCamera" exclusive_caps=1
```
OS 起動時に自動ロードする場合:
```bash
echo "v4l2loopback" | sudo tee /etc/modules-load.d/yoricamera.conf
echo 'options v4l2loopback video_nr=10 card_label="YoriCamera" exclusive_caps=1' | sudo tee /etc/modprobe.d/yoricamera.conf
```

### 3. PC CLI のビルド・配置（Zig 0.17.1）
```bash
cd pc
zig build test
zig build -Doptimize=ReleaseFast

# Arch 系（~/.local/bin が PATH にある環境）
ln -sfn "$PWD/zig-out/bin/yoricamera" ~/.local/bin/yoricamera
# Debian / Ubuntu 系（全シェル共通の PATH へ配置する場合）
sudo ln -sfn "$PWD/zig-out/bin/yoricamera" /usr/local/bin/yoricamera
```

### 4. Android アプリのビルド・インストール
```bash
cd android
./gradlew testDebugUnitTest assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

### 5. 配信開始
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

## クイックスタート（Windows 11）

Windows 11（Build 22000 以降）標準の `MFCreateVirtualCamera` と Microsoft H.264 MFT デコーダを使用するため、**サードパーティ製ドライバ・テスト署名・FFmpeg DLL はすべて不要** です。Android アプリ（APK）は Linux 版と完全共通です。

### 1. ビルド（Zig `0.17.1` — Linux からのクロスビルドにも対応）
```bash
cd win
zig build test
zig build -Doptimize=ReleaseFast
```
`win/zig-out/bin/` に以下が生成されます（どちらも Windows 標準 DLL のみに依存）:
- `YoriCameraVcam.dll`（Windows 11 FrameServer 用仮想カメラ COM DLL）
- `yoricamera.exe`（Windows 11 CLI）

### 2. インストール（推奨: ネイティブ `.exe` インストーラー）
GitHub Releases から **`YoriCamera-Setup-vX.Y.Z-x86_64.exe`** をダウンロードし、ダブルクリックして実行してください。
- UAC 承認後、`C:\Program Files\YoriCamera\` への配置・仮想カメラ COM 登録・ADB 未導入時の自動セットアップ（Google 公式 Platform-Tools）・スタートメニュー／デスクトップショートカット作成・Windows 11「設定 → アプリ」へのアンインストーラー登録まで 1 クリックで完了します。
- ※初回実行時に Windows SmartScreen（「Windows によって PC が保護されました」）が表示される場合は、**「詳細情報」→「実行」** を選択してください。

開発者向けに PowerShell（`win/install.ps1` / `win/uninstall.ps1`）からの手動インストールも引き続き利用できます。

> **ADB について**: インストーラーおよび GUI 内の **「ADB を自動セットアップ」** ボタンから Google 公式 Platform-Tools を自動取得できます。既存の `adb.exe` も同フォルダ・`platform-tools\`・`%LOCALAPPDATA%\YoriCamera\platform-tools\`・`PATH`・Android SDK・WinGet から自動検出されます。

### 3. 配信開始（通常権限の PowerShell / コマンドプロンプトで OK）
1. Android を USB デバッグ有効で PC に接続し、**YoriCamera** アプリを起動します。
2. 新しいターミナルを開き、以下を実行したままにします（実行に管理者権限は不要です）:
   ```powershell
   yoricamera --verbose
   ```
3. Windows カメラアプリ / OBS Studio / Discord / Chrome・Edge 等で **`YoriCamera (Windows 仮想カメラ)`** を選択します。終了時は `Ctrl+C` で仮想カメラ登録も自動でクリーンアップされます。

### Windows 11 CLI オプション
```text
yoricamera.exe [options]
  -p, --port <PORT>       ADB forward 用のローカル TCP ポート（既定: 12345）
  -s, --serial <SERIAL>   複数端末接続時の ADB デバイスシリアル
      --width <W>         出力キャンバス幅（偶数・既定: 1920）
      --height <H>        出力キャンバス高さ（偶数・既定: 1080）
      --name <NAME>       仮想カメラ表示名（既定: YoriCamera）
      --adb <PATH>        adb.exe のパスを明示指定（既定: 自動検出）
      --no-adb            `adb forward` を省略し 127.0.0.1:<port> へ直接接続
      --all-users         全ユーザー向けに仮想カメラを登録（要管理者権限）
  -v, --verbose           FPS・解像度・回転などの診断ログを表示
  -h, --help              ヘルプ表示
```

---

## PC ネイティブ GUI アプリ（`desktop/` — Linux & Windows 11 共通）

Rust + `iced` 0.14（MIT ライセンス・完全ネイティブ・GPU 描画）製のデスクトップアプリです。既存の `pc/`・`win/` 配信バックエンドを自動管理し、以下の機能を 1 つのウィンドウから利用できます。

- **ワンクリック配信 ON/OFF** と接続中 Android 端末の自動検出・選択
- **リアルタイム映像プレビュー**（Linux は Unix ソケット、Windows 11 は名前付きパイプから重複デコードなしで表示）
- **スマホカメラのリモート操作**（`yoricamera_ctrl` 経由でレンズ・720p/1080p・30/60fps・2M/4M/8M を PC 側から直接切替）
- **システムトレイ常駐 & USB 自動配信**（ウィンドウを閉じてもバックグラウンド配信を継続）

### ビルド（Linux）
```bash
cd desktop
cargo test
cargo build --release
ln -sfn "$PWD/target/release/yoricamera-gui" ~/.local/bin/yoricamera-gui
cp yoricamera.desktop ~/.local/share/applications/
```

### クロスビルド（Linux → Windows 11 単一 `.exe` インストーラー）
`rustup target add x86_64-pc-windows-gnu` と Zig `0.17.1`（および `llvm-rc` / `llvm-cvtres`）だけで、Linux から Windows 11 向け GUI と単一ファイルインストーラーをビルドできます:
```bash
./desktop/scripts/build-windows-installer.sh
```
`dist/YoriCamera-Setup-vX.Y.Z-x86_64.exe` が生成されます。GUI 単体のみクロスビルドする場合は `./desktop/scripts/build-windows.sh` を実行してください。

---

## CLI オプション（Linux）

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
