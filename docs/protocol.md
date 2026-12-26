# YoriCamera 通信プロトコル仕様（v1）

本ドキュメントは Android（送信側）と Linux PC（受信側）間の通信プロトコルの **Single Source of Truth** である。仕様変更時は本ファイルを先に更新し、`android/` と `pc/` の双方を同期させること。

---

## 1. トランスポート層

### 1.1 映像チャネル（MVP）
- **Android 側（サーバー）**: `android.net.LocalServerSocket("yoricamera_video")`
  - Linux 抽象名前空間 Unix ドメインソケット `localabstract:yoricamera_video` として公開される。
  - `INTERNET` 権限は不要。
- **Linux PC 側（クライアント）**:
  - 以下の ADB ポートフォワーディングを自動実行し、`127.0.0.1:<port>` へ TCP 接続する。
  ```bash
  adb forward tcp:12345 localabstract:yoricamera_video
  ```
  - 既定 TCP ポートは `12345`（PC 側 CLI オプションで変更可能）。

### 1.2 同時接続ポリシー（MVP）
- 映像チャネルのアクティブクライアントは **常に 1 接続のみ** とする。
- 既存のクライアントソケットが残存している状態で新規接続を受理した場合（USB ケーブル瞬間断や PC CLI 再起動など）、Android 側は旧クライアントソケットを即座にクローズし、新クライアントへの配信へ切り替える。

---

## 2. 映像パケット形式

すべてのマルチバイト整数は **Big Endian（ネットワークバイトオーダー）** とする。  
各パケットは **固定 14 バイトのヘッダー** と、それに続く **`payload_len` バイトの H.264 Annex-B ペイロード** で構成される。

```text
 0                   1                   2                   3
 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                        payload_len (u32)                      |  Bytes 0..3
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                      pts_us high (u64 BE)                     |  Bytes 4..7
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|                      pts_us low  (u64 BE)                     |  Bytes 8..11
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
|   flags (u8)  | rotation (u8) |         payload ...           |  Bytes 12..13 + 14..
+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
```

### 2.1 ヘッダーフィールド定義（14 バイト）

| オフセット | サイズ | フィールド名 | 型 | 説明 |
|---:|---:|---|---|---|
| `0` | 4 B | `payload_len` | `u32` (BE) | 後続ペイロードのバイト数。`1 <= payload_len <= 16,777,216`（16 MiB）を有効範囲とする |
| `4` | 8 B | `pts_us` | `u64` (BE) | プレゼンテーション時刻（マイクロ秒）。Android `MediaCodec.BufferInfo.presentationTimeUs` 由来 |
| `12` | 1 B | `flags` | `u8` | ビットフラグ（下表参照） |
| `13` | 1 B | `rotation` | `u8` | 受信側で正立表示するために必要な **時計回り回転角**（下表参照） |
| `14` | `payload_len` B | `payload` | `u8[]` | H.264 Annex-B NAL データ（スタートコード `00 00 00 01` または `00 00 01` を含む） |

### 2.2 `flags` ビット定義

| ビット | マスク | 名称 | 説明 |
|---|---|---|---|
| bit 0 | `0x01` | `FLAG_CONFIG` | ペイロードに SPS / PPS 等のコーデック設定データ（`MediaCodec.BUFFER_FLAG_CODEC_CONFIG`）を含む |
| bit 1 | `0x02` | `FLAG_KEYFRAME` | ペイロードに IDR キーフレーム（`MediaCodec.BUFFER_FLAG_KEY_FRAME`）を含む |
| bit 2–7 | `0xFC` | Reserved | 予約領域。送信側は常に `0` を設定し、受信側は未知ビットを無視する（将来の後方互換性確保） |

> **注記**: 端末のハードウェアエンコーダによっては、SPS/PPS と IDR フレームを 1 バッファにまとめて出力する場合がある（`flags = 0x03`）。受信側は `FLAG_CONFIG` と `FLAG_KEYFRAME` が別パケットで届く場合と、同一パケットで届く場合の両方を正常処理すること。

### 2.3 `rotation` 値定義

| 値 | 意味（受信側の時計回り回転角） |
|---:|---|
| `0` | `0°`（回転不要） |
| `1` | `90°` 時計回り |
| `2` | `180°` 回転 |
| `3` | `270°` 時計回り（90° 反時計回り） |
| `4`–`255` | 不正値（受信側はプロトコル異常とみなし再接続する） |

- Android 側がセンサー向き・前面/背面カメラ向き・端末ディスプレイ向きを統合して「PC 側で正立させるために必要な時計回り回転角」を算出し、`0`〜`3` のいずれかを毎パケットに格納する。

---

## 3. 接続・再接続・設定変更シーケンス

```mermaid
sequenceDiagram
    participant PC as Linux PC CLI (Zig)
    participant ADB as ADB Forward
    participant AND as Android App (MediaCodec)

    PC->>ADB: adb forward tcp:12345 localabstract:yoricamera_video
    PC->>AND: TCP Connect (127.0.0.1:12345)
    Note over AND: 旧クライアントがあればクローズ
    AND-->>PC: キャッシュ済み最新 CONFIG パケット (SPS/PPS, flags=0x01)
    Note over AND: PARAMETER_KEY_REQUEST_SYNC_FRAME を発行
    AND-->>PC: KEYFRAME パケット (IDR, flags=0x02)
    loop 映像配信中
        AND-->>PC: Video Packet (14B Header + Annex-B NAL)
    end
    Note over AND: 解像度 / FPS / レンズ変更
    AND-->>PC: 新 CONFIG パケット (SPS/PPS)
    AND-->>PC: 新 KEYFRAME パケット (IDR)
    Note over PC: AVFrame のサイズ / rotation 変化を検出し<br/>swscale & V4L2 フォーマットを再設定
```

### 3.1 Android 側（送信側）の必須動作
1. エンコーダから `BUFFER_FLAG_CODEC_CONFIG` を受け取ったら、最新の SPS/PPS バイト列をメモリにキャッシュし、`FLAG_CONFIG` パケットとして送信する。
2. 新規クライアント接続時（再接続含む）:
   - エンコーダが稼働中かつキャッシュ済み SPS/PPS が存在する場合、**最初に必ずキャッシュ済み `CONFIG` パケットを送信**する。
   - 直後に `MediaCodec.setParameters` で `PARAMETER_KEY_REQUEST_SYNC_FRAME` を送信し、即座に IDR キーフレームを生成させる。
3. 送信ソケット書き込みで `IOException`（切断・Broken pipe 等）が発生した場合、エンコーダ自体は止めずにクライアントソケットのみクローズし、次の接続待機へ戻る。

### 3.2 Linux PC 側（受信側）の必須動作
1. TCP ストリームはパケット境界を保証しないため、ヘッダー 14 バイトおよび `payload_len` バイトの読み取りには必ず完全読み取り（`readFull` ループ）を行う。
2. 接続直後は、有効な `CONFIG`（SPS/PPS）を受信するまで通常 P/B フレームを破棄し、`CONFIG` 受信後の最初の `KEYFRAME` からデコードを開始する（破損・緑画面の防止）。
3. 以下のいずれかを検出した場合、ソケットを閉じて自動再接続ループ（`adb forward` 再実行を含む）へ移行する:
   - ソケット EOF または I/O エラー
   - `payload_len == 0` または `payload_len > 16,777,216`
   - `rotation > 3`

---

## 4. 制御チャネル（`yoricamera_ctrl`、v1.1）

映像ストリーム（`yoricamera_video`）の低遅延性とパース単純性を保つため、PC 側からのリモート操作・状態同期は完全に別ソケットへ分離する。

### 4.1 トランスポート層
- **Android 側（サーバー）**: `android.net.LocalServerSocket("yoricamera_ctrl")`
  - Linux 抽象名前空間 Unix ドメインソケット `localabstract:yoricamera_ctrl` として公開（`INTERNET` 権限不要）。
  - 同時接続ポリシーは映像チャネルと同様（常に最新 1 クライアントのみ保持し、新規接続時は旧ソケットをクローズ）。
- **PC 側（クライアント）**:
  ```bash
  adb forward tcp:12346 localabstract:yoricamera_ctrl
  ```
  - 既定 TCP ポートは `12346`（既定の映像ポート `12345` + 1）。

### 4.2 メッセージ形式（NDJSON）
- UTF-8 エンコードされた **1 行 1 JSON（`\n` 終端）** とする。1 行の最大長は `65,536` バイト。
- 未知フィールドは後方互換性のため無視する。

#### Android → PC: `state`（接続直後および状態変更時に送信）
```json
{"type":"state","lens":"back","available_lenses":["front","back","wide"],"resolution":"1080p","width":1920,"height":1080,"available_resolutions":["720p","1080p"],"fps":30,"available_fps":[30,60],"bitrate_mbps":4,"actual_fps":30,"streaming":true}
```

| フィールド | 型 | 値 |
|---|---|---|
| `lens` | `string \| null` | `"front"` / `"back"` / `"wide"`（カメラ未初期化時は `null`） |
| `available_lenses` | `string[]` | 端末で利用可能なレンズ一覧（`"front"`, `"back"`, `"wide"`） |
| `resolution` | `string` | 選択中の解像度ラベル（`"720p"` / `"1080p"`） |
| `width`, `height` | `int` | 選択中のエンコード幅・高さ |
| `available_resolutions` | `string[]` | 選択中レンズで利用可能な解像度ラベル一覧 |
| `fps` | `int` | 選択中の目標 FPS（`30` / `60`） |
| `available_fps` | `int[]` | 選択中レンズ・解像度で利用可能な FPS 一覧 |
| `bitrate_mbps` | `int` | 選択中のビットレート（`2` / `4` / `8`） |
| `actual_fps` | `int` | Android 側で実測したエンコード FPS |
| `streaming` | `bool` | エンコーダおよびカメラセッション稼働中か |

#### PC → Android: `get_state` / `set`
- 最新状態を手動要求:
  ```json
  {"type":"get_state"}
  ```
- 設定変更（指定されたフィールドのみ適用、`lens` → `resolution` → `fps` → `bitrate_mbps` の順で反映）:
  ```json
  {"type":"set","lens":"front"}
  {"type":"set","resolution":"720p","fps":60,"bitrate_mbps":8}
  ```

#### Android → PC: `error`
- 不正 JSON または未対応コマンド受信時に通知:
  ```json
  {"type":"error","message":"invalid command"}
  ```
