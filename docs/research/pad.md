# Steam Input 向けの仮想 Joy-Con (L) と (R)

RC10 は Joy-Con 2 から受け取った入力を初代 Joy-Con 互換の独立した USB HID 機器 2 台に変換する。Steam 側での検出、結合と軸の検証は未実施。Bridge から Steam の設定を書き換える処理はない。

## 出力経路

[VIIPER v0.10.0](https://github.com/Alia5/VIIPER/tree/84adecba3a7e109a02a76a8c4ba63192adb9080a/device) はキーボードとマウスを担当する。Rust 側は左右別のループバック専用 USB/IP エンドポイントを提供する。4 台を同じ管理対象の仮想コントローラーに接続し、開始失敗時と終了時は所有する接続だけを逆順に解除する。プロファイルの変更で再列挙しない。旧 ns2pro は互換性の回帰試験に残した。

| 仮想機器 | USB VID/PID | 種類 | 標準入力 0x30 のスティック | IMU の並び |
| --- | --- | --- | --- | --- |
| Joy-Con (L) | 057e:2006 | 1 | 6–8 | Y, −X, Z |
| Joy-Con (R) | 057e:2007 | 2 | 9–11 | Y, X, −Z |

オフセットにはレポート ID を含む。左右で異なる固定の合成シリアルとローカル管理アドレスを返す。実機の識別情報やペアリングデータを返さない。USB の 0x80 要求、0x01 の機器情報・入力形式・読み取り専用の合成校正・IMU 有効化などに応答する。ホストの要求を実機に転送しない。振動、実機への LED 転送、初代にない C ボタンは対象外。

ボタンは 3–5 バイトに分け、SL/SR も左右別に維持する。スティックは各軸 12 bit、中心 2048。IMU 有効時は 13 バイト目から加速度と角速度を符号付き 16 bit リトルエンディアンで格納する。±8 g、±2000 度/秒相当を想定し、3 枠には最新の同じ値を入れる。各枠に別時刻の標本を復元する機能はない。ホストの割り込み読み取りには約 8 ms 周期で応答する。短い押下の変化は最大 64 件保持し、100 ms を過ぎた変化は廃棄する。ニュートラル化で保留中の変化を消す。

RC20 以降は両手モードで右のみが既定。選択側の角速度をその側にだけ送り、非選択側は 3 枠ともゼロにする。加速度は各側の値を使う。静止中のゼロ角速度は有効な値として扱う。Independent では各側が自分の IMU を使う。上表の軸配置は SDL が左右で行う符号補正の後に同じ方向を得るためのもので、Steam 内部の変換係数は未確認。

## 検証

`cargo test --locked -p jc2-output` で記述子、識別、コマンド応答、左右別の入力と解除を確認する。ハッシュ確認済みの VIIPER 実行ファイルを環境変数 `JC2_TEST_VIIPER` に指定し、次の試験で実際のサーバーも起動できる。

```powershell
cargo test --locked -p jc2-output --test viiper_protocol native_viiper_three_stream_smoke -- --ignored --exact
```

Windows の接続先を模擬し、旧 Pro 経路の回帰試験後に既定の新規セッションを開始する。試験用ホストで左右を別々にインポートし、初期応答、校正、IMU、短い入力、停止時の解放を検査する。実機確認では Windows に左右の機器が現れること、Steam の結合前後の表示、各軸の符号・倍率、優先側の切断と再接続、G600 との共存を確認する。

## 参照

- [USB/IP protocol](https://docs.kernel.org/usb/usbip_protocol.html)
- [Nintendo Switch HID レポート](https://github.com/dekuNukem/Nintendo_Switch_Reverse_Engineering/blob/master/bluetooth_hid_notes.md) と [SPI 校正領域](https://github.com/dekuNukem/Nintendo_Switch_Reverse_Engineering/blob/master/spi_flash_notes.md)
- SDL の [Switch](https://github.com/libsdl-org/SDL/blob/b3280307b6e1feaf0a0759c9c9e963dc795fb2eb/src/joystick/hidapi/SDL_hidapi_switch.c) と [Switch 2](https://github.com/libsdl-org/SDL/blob/b3280307b6e1feaf0a0759c9c9e963dc795fb2eb/src/joystick/hidapi/SDL_hidapi_switch2.c) の軸変換
