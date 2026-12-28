<p align="center">
  <img src="assets/yoricamera-256.png" width="96" height="96" alt="YoriCamera icon" />
</p>

<h1 align="center">YoriCamera</h1>

<p align="center">
  Android スマートフォンを <strong>USB デバッグ（ADB）経由</strong> で Linux / Windows 11 PC の仮想 Web カメラとして利用する、<br />
  完全無料・透かしなしのローカル USB 接続カメラアプリです。
</p>

<p align="center">
  <a href="https://github.com/kamityou/YoriCamera/releases/latest">最新リリースをダウンロード（v0.2.4）</a>
  ·
  <a href="docs/SPEC.md">仕様書</a>
  ·
  <a href="docs/protocol.md">通信プロトコル</a>
  ·
  <a href="DESIGN.md">UI デザイン指針</a>
</p>

---

## 主な特徴

- **プライバシー重視（映像・制御は完全オフライン）**:
  - 映像配信（`yoricamera_video`）とリモート制御（`yoricamera_ctrl`）は **ローカル USB ADB 完結** で、Android アプリは `INTERNET` 権限を一切要求しません（さらに接続元 UID 検証で他アプリからの接続を遮断）。
  - PC GUI の「更新を確認」（既定では自動確認 OFF・ユーザー操作または設定 ON 時のみ GitHub Releases API へアクセス）および「ADB を自動セットアップ」（手動実行時のみ Google 公式 URL から取得）に限り、任意で HTTPS 通信を使用します。
- **低遅延パイプライン**:
  - **Linux**: `Camera2` → `MediaCodec`（H.264 ゼロコピー Surface）→ USB ADB → `libavcodec`（`AV_CODEC_FLAG_LOW_DELAY`）→ `v4l2loopback`（`V4L2_PIX_FMT_YUV420`）
  - **Windows 11**: `Camera2` → `MediaCodec` → USB ADB → Windows 標準 `CLSID_MSH264DecoderMFT`（低遅延 NV12 デコード・外部 FFmpeg 不要）→ `MFCreateVirtualCamera` / Windows FrameServer（OBS / Discord / Windows カメラ / ブラウザ全対応・サードパーティ製ドライバ不要）
- **60fps & 広角レンズ対応**:
  - Android `Camera2` の `HIGH_SPEED`（58〜62fps）・MediaTek `hfpsMode=[1]`（`MTK_HFPS`）・通常 `30fps` を自動判定し、非対応レンズや構成失敗時は安全に通常 `30fps` へフォールバックします。
  - Windows 11 仮想カメラの既定メディアタイプは **`1920×1080 @ 60fps`**（NV12）で、`1080p30` / `720p60` / `720p30` / `RGB32` にも対応します。
- **待機中ロゴ画面**: スマホ未接続・待機時は真っ暗ではなく、YoriCamera のロゴとステータス画面を表示します（Windows 11 / Linux 仮想カメラ・PC GUI 共通）。
- **PC ネイティブ GUI & リモート操作**: Rust + `iced` 0.14 製の共通 GUI から、ライブプレビュー・レンズ / 解像度 / FPS / ビットレートのリモート切替・トレイ常駐・USB 自動配信を操作できます。
- **ADB 自動セットアップ & 自動アップデート**:
  - PC GUI / Windows インストーラーから Google 公式 Platform-Tools をワンクリックで取得できます（手動実行時のみ HTTPS 通信）。
  - GitHub Releases の更新確認・`SHA256SUMS.txt` 必須検証（フェイルクローズ）・更新適用に対応しています（起動時自動確認は既定 OFF。Windows は OS 標準 SChannel TLS、Linux は `rustls`）。接続中の Android 端末へ USB 経由（`adb install -r`）で APK を更新できるため、Android 側の `INTERNET` 権限ゼロを維持します。
- **堅牢な自動復帰**: 起動・再接続時に自動で `adb forward` を実行し、ケーブル抜き差しやアプリ再起動・OBS / Discord 接続中の設定変更から暗転なしで自動復帰します。

---

## ダウンロード（最新版）

[**GitHub Releases（最新版）**](https://github.com/kamityou/YoriCamera/releases/latest) から各環境向けの配布ファイルを取得できます（現行バージョン: **`v0.2.4`**）。

| プラットフォーム | ファイル名 | 内容 |
| --- | --- | --- |
| **Windows 11 (x64)** | `YoriCamera-Setup-vX.Y.Z-x86_64.exe` | 単一 `.exe` インストーラー（GUI・CLI・仮想カメラ DLL・アンインストーラー同梱） |
| **Debian 13 / Ubuntu 24.04 (x64)** | `yoricamera_X.Y.Z_debian13_amd64.deb`<br />`yoricamera_X.Y.Z_ubuntu2404_amd64.deb` | ネイティブ `.deb` パッケージ（`apt` で依存解決・`v4l2loopback` 設定・アイコン・GUI/CLI を一括導入） |
| **Arch / CachyOS (x64)** | [`packaging/arch/PKGBUILD`](packaging/arch/PKGBUILD) | ソースビルド型 `PKGBUILD`（`makepkg -si` で `pacman` 管理導入・AUR 対応） |
| **Android (7.0+ / API 24+)** | `YoriCamera-vX.Y.Z-android.apk` | Linux / Windows 11 共通 Android アプリ（正式リリース署名） |
| **Linux 汎用 (x86_64)** | `YoriCamera-vX.Y.Z-linux-x86_64.tar.gz` | Linux PC CLI / GUI ビルド済みアーカイブ |
| **検証用ハッシュ** | `SHA256SUMS.txt` | 配布ファイルの SHA-256 チェックサム（GUI 自動更新でも検証） |

### 動作確認済み環境

- **PC**: Windows 11 / Arch 系（CachyOS）/ Debian 13 (Trixie)
- **Android**:
  - Xiaomi 13T Pro（`23088PND5R` / MediaTek Dimensity 9200+ — 背面 `1080p 60fps`・広角 `0.6x`・前面カメラ・Windows 11 連携・更新確認すべて `v0.2.2` 実機確認済み）
  - moto g100 pro
  - Xperia XZ1
  - Pixel 10a

---

## 構成

- [`android/`](android/) — Android アプリ（Kotlin 2.x / Jetpack Compose / `minSdk = 24`）
- [`pc/`](pc/) — Linux PC CLI（Zig `0.17.1` + 外部公式 `translate-c` + `libavcodec`/`libavutil`/`libswscale`）
- [`win/`](win/) — Windows 11 仮想カメラ COM DLL + CLI（Zig `0.17.1` + Windows 11 `MFCreateVirtualCamera` + 標準 H.264 MFT・外部 DLL 不要）
- [`desktop/`](desktop/) — PC ネイティブ GUI アプリ（Rust + `iced` 0.14 / Linux & Windows 11 共通・ライブプレビュー・トレイ常駐・USB 自動接続・リモート操作 `yoricamera_ctrl`・自動更新）
- [`desktop/installer/`](desktop/installer/) — Windows 11 単一 `.exe` SFX インストーラー（Rust 純 Win32 / UAC `requireAdministrator` / `FrameServer` 自動制御）
- [`packaging/`](packaging/) — Linux ネイティブパッケージ定義（`arch/PKGBUILD`・`deb/build-deb.sh`・`common/` `v4l2loopback` 設定）
- [`.github/workflows/release-linux.yml`](.github/workflows/release-linux.yml) — GitHub Releases 公開時に Debian 13 / Ubuntu 24.04 `.deb` を自動ビルド・添付するワークフロー
- [`assets/`](assets/) — 共通アプリアイコン（`yoricamera-256.png` / `yoricamera.ico`）
- [`LICENSE`](LICENSE) / [`THIRD_PARTY_NOTICES.txt`](THIRD_PARTY_NOTICES.txt) — MIT ライセンスおよびサードパーティ依存の帰属表示
- [`docs/SPEC.md`](docs/SPEC.md) — 要件・機能構成・UI レイアウト仕様
- [`docs/protocol.md`](docs/protocol.md) — 通信プロトコル仕様（Single Source of Truth）
- [`DESIGN.md`](DESIGN.md) — Android UI デザインシステム

---

## クイックスタート（Windows 11）

Windows 11（Build 22000 以降）標準の `MFCreateVirtualCamera` と Microsoft H.264 MFT デコーダを使用するため、**サードパーティ製ドライバ・テスト署名・FFmpeg DLL はすべて不要** です。

### 1. インストール（推奨: 単一 `.exe` インストーラー）

1. [GitHub Releases](https://github.com/kamityou/YoriCamera/releases/latest) から **`YoriCamera-Setup-vX.Y.Z-x86_64.exe`** と **`YoriCamera-vX.Y.Z-android.apk`** をダウンロードします。
2. `YoriCamera-Setup-vX.Y.Z-x86_64.exe` をダブルクリックして実行します。
   - UAC 承認後、`C:\Program Files\YoriCamera\` への配置・仮想カメラ COM 登録（`FrameServer` の停止 / 権限設定 / 再起動・ロック中 DLL の自動退避更新）・ADB 未導入時の自動セットアップ（Google 公式 Platform-Tools）・ショートカット作成・Windows 11「設定 → アプリ」へのアンインストーラー登録まで 1 クリックで完了します。
   - 既存バージョンの上書きインストールにも対応しています。
   - 初回実行時に Windows SmartScreen（「Windows によって PC が保護されました」）が表示された場合は、**「詳細情報」→「実行」** を選択してください。
3. Android 端末を **USB デバッグ有効** で接続し、APK をインストールします（PC GUI の更新機能からの USB 導入、または `adb install -r YoriCamera-vX.Y.Z-android.apk` でも導入できます）。

> **ADB について**: インストーラーおよび GUI 内の **「ADB を自動セットアップ」** ボタンから Google 公式 Platform-Tools を自動取得できます。既存の `adb.exe` も同フォルダ・`platform-tools\`・`%LOCALAPPDATA%\YoriCamera\platform-tools\`・`PATH`・Android SDK・WinGet から自動検出されます。

### 2. 配信開始

1. Android を USB デバッグ有効で PC に接続し、スマホ側で **YoriCamera** アプリを起動します。
2. PC 側で **YoriCamera**（GUI）を起動し、**「配信を開始」** を押します（既定では USB 接続時に自動で配信開始します）。
3. Windows カメラアプリ / OBS Studio / Discord / Chrome・Edge 等で **`YoriCamera (Windows 仮想カメラ)`** を選択します。
   - 待機中（スマホ未接続時）は YoriCamera のロゴ画面が表示されます。

### 開発者向け: ソースからのビルド & CLI 利用（Windows 11）

Zig `0.17.1` で Linux / Windows のどちらからでもクロスビルド可能です:

```bash
cd win
zig build test
zig build -Doptimize=ReleaseFast
```

`win/zig-out/bin/` に以下が生成されます（どちらも Windows 標準 DLL のみに依存）:
- `YoriCameraVcam.dll`（Windows 11 FrameServer 用仮想カメラ COM DLL）
- `yoricamera.exe`（Windows 11 CLI）

単一 `.exe` インストーラーは Linux から次のスクリプトで生成できます（後述）:
```bash
./desktop/scripts/build-windows-installer.sh
```

手動インストール／アンインストール用に PowerShell（`win/install.ps1` / `win/uninstall.ps1`）も同梱しています。CLI を直接使う場合は通常権限の PowerShell / コマンドプロンプトから実行できます（`Ctrl+C` で仮想カメラ登録も自動クリーンアップ）:

```powershell
yoricamera --verbose
```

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
      --status-json       GUI 連携用の NDJSON ステータスを stdout へ出力
  -v, --verbose           FPS・解像度・回転などの診断ログを表示
  -h, --help              ヘルプ表示
```

---

## クイックスタート（Linux）

### 1. パッケージでインストール（推奨・ネイティブ方式）

#### Debian 13 (Trixie) / Ubuntu 24.04+ 系（`.deb` パッケージ）
[GitHub Releases](https://github.com/kamityou/YoriCamera/releases/latest) から環境に合った `.deb`（`debian13` または `ubuntu2404`）をダウンロードし、`apt` で導入します:
```bash
sudo apt install ./yoricamera_*_debian13_amd64.deb
# Ubuntu 24.04 の場合:
# sudo apt install ./yoricamera_*_ubuntu2404_amd64.deb
```
- `yoricamera-gui`・`yoricamera`・アイコン・デスクトップエントリ・`/usr/lib/modules-load.d/yoricamera.conf`・`/usr/lib/modprobe.d/yoricamera.conf` が自動配置され、`adb`・`v4l2loopback-dkms`・`v4l-utils`・FFmpeg 依存も自動で入ります。
- 以後のアップデートは GUI の **「更新を確認」→「アップデート」**（`pkexec apt-get install -y` によるネイティブ更新）または新しい `.deb` の `sudo apt install` で行えます。
- **Secure Boot が有効な場合**: `v4l2loopback-dkms` のロードには MOK 登録または Secure Boot 無効化が必要です。
- **権限エラーが出る場合**: `sudo usermod -aG video,plugdev "$USER"` を実行して再ログインしてください。

#### Arch / CachyOS 系（`PKGBUILD` / `makepkg`）
```bash
git clone https://github.com/kamityou/YoriCamera.git
cd YoriCamera
# タグ済みリリースを AUR 形式でビルド・導入する場合:
cd packaging/arch && makepkg -si
# ローカル作業ツリーから直接 .pkg.tar.zst をビルド・導入する場合:
# ./packaging/arch/build-local.sh --install
```
- `pacman` 管理下に `/usr/bin/yoricamera-gui`・`/usr/bin/yoricamera`・アイコン・`.desktop`・`v4l2loopback` 自動ロード設定が導入されます。
- CachyOS（`linux-cachyos`）は `v4l2loopback` がカーネル標準同梱です。通常の Arch Linux の場合は `v4l2loopback-dkms` と対応カーネルヘッダ（例: `linux-headers`）も導入してください。
- アンインストールは `sudo pacman -Rns yoricamera` で綺麗に戻せます。

### 2. Android アプリのインストール
[GitHub Releases](https://github.com/kamityou/YoriCamera/releases/latest) から `YoriCamera-vX.Y.Z-android.apk` を取得し、`adb install -r`（または PC GUI 内の更新機能）で導入します。ソースからデバッグ版をビルドする場合:
```bash
cd android
./gradlew testDebugUnitTest assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk
```
リリース署名ビルド（`./gradlew assembleRelease`）を行う場合は、環境変数（`YORICAMERA_KEYSTORE_PATH` / `YORICAMERA_KEYSTORE_PASSWORD` / `YORICAMERA_KEY_ALIAS` / `YORICAMERA_KEY_PASSWORD`）または Git 管理外の `android/local.properties` に `yoricamera.storeFile`・`yoricamera.storePassword`・`yoricamera.keyAlias`・`yoricamera.keyPassword` を設定してください。

### 3. 配信開始
1. Android を USB デバッグ有効で PC に接続し、**YoriCamera** アプリを起動します。
2. アプリメニューから **YoriCamera**（`yoricamera-gui`）を起動するか、CLI を直接実行します:
   ```bash
   yoricamera --device /dev/video10 --port 12345 --verbose
   ```
3. OBS Studio / Discord / ブラウザ等でカメラデバイス **"YoriCamera"**（`/dev/video10`）を選択します。単体プレビュー確認は以下でも行えます:
   ```bash
   ffplay -fflags nobuffer -flags low_delay -f v4l2 -i /dev/video10
   ```

```text
yoricamera [options]
  --device <path>          出力先 V4L2 デバイス（既定: /dev/video10）
  --port <num>             ADB forward 用のローカル TCP ポート（既定: 12345）
  --serial <id>            複数端末接続時の ADB デバイスシリアル
  --preview-socket <path>  GUI プレビュー送出用の Unix ソケットパス
  --status-json            GUI 連携用の NDJSON ステータスを stdout へ出力
  --verbose, -v            デバッグログ（フレーム・回転・再接続詳細）を表示
  --no-adb                 `adb forward` を省略し 127.0.0.1:<port> へ直接接続（テスト用）
  --help, -h               ヘルプ表示
```

### 開発者向け: Linux ソースからの手動ビルド & パッケージ生成

#### Arch / CachyOS 系 依存パッケージ
```bash
sudo pacman -S zig rust ffmpeg android-tools v4l-utils
```

#### Debian 13 (Trixie) / Ubuntu 24.04+ 系 依存パッケージ（実機検証済み）
```bash
sudo apt update
sudo apt install -y \
  git pkg-config build-essential dpkg-dev adb android-sdk-platform-tools-common \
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

Debian / Ubuntu 上でローカル `.deb` を生成する場合:
```bash
./packaging/deb/build-deb.sh
```

CLI 単体を手動ビルドする場合（他 PC へバイナリを持ち運ぶ場合は `-Dcpu=baseline` を付けてください）:
```bash
cd pc
zig build test -Dcpu=baseline
zig build -Doptimize=ReleaseFast -Dcpu=baseline
```
`v4l2loopback` を手動ロードする場合:
```bash
sudo modprobe v4l2loopback video_nr=10 card_label="YoriCamera" exclusive_caps=1
```

---

## PC ネイティブ GUI アプリ（`desktop/` — Linux & Windows 11 共通）

Rust + `iced` 0.14（MIT ライセンス・完全ネイティブ・GPU 描画）製のデスクトップアプリです。既存の `pc/`・`win/` 配信バックエンドを自動管理し、以下の機能を 1 つのウィンドウから利用できます。

- **ワンクリック配信 ON/OFF** と接続中 Android 端末の自動検出・選択
- **リアルタイム映像プレビュー**（Linux は Unix ソケット、Windows 11 は名前付きパイプから重複デコードなしで表示）
- **待機中ロゴ表示**（未接続・待機時も YoriCamera のロゴと案内を表示）
- **スマホカメラのリモート操作**（`yoricamera_ctrl` 経由でレンズ・720p/1080p・30/60fps・2M/4M/8M を PC 側から直接切替）
- **アップデート機能**（**「更新を確認」** / **「起動時に更新を確認」**（既定 OFF）— GitHub Releases の SemVer 比較と `SHA256SUMS.txt` 必須検証に対応。Windows は SChannel TLS + `.exe` インストーラー連携、Debian/Ubuntu は `.deb` + `pkexec apt-get install` ネイティブ更新、Arch 系は `pacman`/AUR 案内、USB 経由での Android APK 更新にも対応）
- **ADB 自動セットアップ**（**「ADB を自動セットアップ」** ボタンで Google 公式 Platform-Tools をワンクリック導入）
- **システムトレイ常駐 & USB 自動配信**（ウィンドウを閉じてもバックグラウンド配信を継続、共通アプリアイコン対応）

### ビルド（Linux）
```bash
cd desktop
cargo test
cargo build --release
ln -sfn "$PWD/target/release/yoricamera-gui" ~/.local/bin/yoricamera-gui
install -Dm644 ../assets/yoricamera-256.png ~/.local/share/icons/hicolor/256x256/apps/yoricamera.png
install -Dm644 yoricamera.desktop ~/.local/share/applications/yoricamera.desktop
```

### クロスビルド（Linux → Windows 11 単一 `.exe` インストーラー）
`rustup target add x86_64-pc-windows-gnu` と Zig `0.17.1`（および `llvm-rc` / `llvm-cvtres`）だけで、Linux から Windows 11 向け GUI と単一ファイルインストーラーをビルドできます:
```bash
./desktop/scripts/build-windows-installer.sh
```
`dist/YoriCamera-Setup-vX.Y.Z-x86_64.exe` が生成されます。GUI 単体のみクロスビルドする場合は `./desktop/scripts/build-windows.sh` を実行してください。

---

## トラブルシューティング

### Linux
- **`ffplay` で `Not a video capture device` が出る／OBS・Discord に表示されない**  
  `exclusive_caps=1` の仕様上、`yoricamera` が起動してフレーム出力（待機ロゴまたはカメラ映像）を開始するまでキャプチャデバイスとして公開されません。先に `yoricamera`（または GUI）を起動してからアプリ側のカメラ一覧を開き直してください。
- **OBS / Discord で映像を表示したまま解像度や縦横向きを変更した場合**  
  `v4l2loopback` はコンシューマ接続中にネイティブ解像度を変更できないため、`yoricamera` が自動的に現在キャンバスへリアルタイム拡大縮小（縦横切替時はアスペクト比維持のレターボックス／ピラーボックス）して配信を途切れさせずに継続します。ネイティブ解像度自体を切り替えたい場合は、コンシューマ側を閉じた状態で解像度・向きを変更してください。

### Windows 11 / 共通
- **SmartScreen の警告が表示される**  
  個人開発の未署名バイナリのため初回実行時に表示される場合があります。**「詳細情報」→「実行」** を選択してください。
- **上書きインストール時にファイル使用中エラーや `0xC00D36B2` が出る**  
  `v0.2.2` 以降のインストーラーでは `FrameServer` の停止・アクセス権設定・再起動およびロック中 `YoriCameraVcam.dll` の退避更新を自動処理します。それでも解消しない場合は、OBS / Discord / カメラアプリを閉じて PC を再起動してから再度実行してください。
- **60fps が選べない／30fps のままになる**  
  端末およびレンズごとのハードウェア仕様に依存します（例: Xiaomi 13T Pro では超広角・前面は 30fps まで、背面標準カメラは MediaTek `hfpsMode` により `1080p 60fps` に対応）。背面標準レンズを選択し、Android アプリと PC 側の両方を最新バージョン（`v0.2.2` 以降）へ更新してください。
- **「更新を確認」で TLS エラー（`no TLS backend is configured`）が出る**  
  旧 `v0.2.1` の Windows ビルドでの既知不具合です。`v0.2.2` で OS 標準 SChannel に対応済みのため、[GitHub Releases](https://github.com/kamityou/YoriCamera/releases/latest) から `v0.2.2` 以降のインストーラーを手動で上書きインストールしてください。
- **ADB が見つからない／スマホが認識されない**  
  データ転送対応の USB ケーブルで接続し、スマホ側で「USB デバッグ」と PC の接続許可を有効にしてください。`adb` が未導入の場合は GUI の **「ADB を自動セットアップ」** ボタンを使用してください。

### 既知の制限・ライセンス
- **対応外環境**: Windows 10（`MFCreateVirtualCamera` 非対応）、macOS、マイク音声転送、背景ぼかしは現時点で非対応です。
- **Android APK の署名について**: `v0.2.3` 以降の配布 APK（`YoriCamera-vX.Y.Z-android.apk`）は正式リリース署名ビルド（`debuggable=false`）です。`v0.2.2` 以前のデバッグ署名版（`*-android-debug.apk`）が入っている端末へ初めて移行する場合は、一度旧アプリをアンインストールしてからインストールしてください。
- **ライセンス**: 本体ソースコードは [MIT License](LICENSE) です。同梱・動的リンクするサードパーティ依存の詳細は [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt) をご確認ください。

---

## 開発メモ

本プロジェクトの設計・実装・ドキュメント作成には、AI コーディングツール **Google Antigravity**（モデル: **Neon** / **Helium**）を活用しています。動作確認および公開判断は開発者が行っています。
