# Steam Input と仮想 Switch 2 Pro Controller

## 対象とする機器

同梱の [VIIPER v0.10.0](https://github.com/Alia5/VIIPER/tree/84adecba3a7e109a02a76a8c4ba63192adb9080a/device/ns2pro) の `ns2pro` を使用する。USB の識別子は `057e:2069`。左右の Joy-Con 2 を一台の有線 Nintendo Switch 2 Pro Controller にまとめる。初代 Switch Pro Controller の USB プロトコルには対応しない。初代用の製品 ID への変更も行わない。

[Steamworks の ISteamInput](https://partner.steamgames.com/doc/api/ISteamInput) は `Switch2_ProGyro_Move` に Pro コントローラーまたは右 Joy-Con のジャイロを割り当てる。Bridge の既定プロファイルでも右の角速度と加速度を扱う。Steam クライアントでの機器検出、ゲーム内での軸方向・倍率・遅延は実機試験が必要。

## 変換と出力

- キーボード、マウス、ゲームパッドの三つのストリームを同じ所有ハブに接続する。プロファイルの変更でデバイスは再列挙しない。使用しない出力はニュートラルにする。
- [VIIPER の実装](https://github.com/Alia5/VIIPER/blob/84adecba3a7e109a02a76a8c4ba63192adb9080a/device/ns2pro/inputstate.go) と固定した Rust クライアントの入力は **24 バイト**。同版の説明文にある 27 バイトとは異なる。電池情報は作成時のメタデータに含まれる。
- ボタンは名称で対応付ける。Chat は C へ、SL と SR はそれぞれ GL と GR へ割り当てる。左右にある同名のレールボタンはまとめて扱う。両スティックは 12 bit のまま、中心 2048、Y 正方向が上。ニュートラルでは全ボタンを解放し、IMU の全軸をゼロにする。
- 返送される振動と LED 情報は受信して読み捨てる。実機への振動・LED 転送は対象外。
- 起動時に一つでもストリームの接続に失敗した場合は、このセッションで接続済みのものだけを逆順に解除する。

| 入力ストリーム上のバイト位置 | 内容 | USB HID 共通レポート上の位置 |
| --- | --- | --- |
| 0–3 | ボタン、u32 | 0x05–0x08、ビットを再配置 |
| 4–11 | LX、LY、RX、RY、各 u16 | 0x0B–0x10、2 軸ずつ 3 バイト |
| 12–17 | 加速度 XYZ、各 i16 | 0x31–0x36 |
| 18–23 | 角速度 XYZ、各 i16 | 0x37–0x3C |

位置はゼロ起算、複数バイト値はリトルエンディアン。USB HID では先頭のレポート ID を含む。ホストが IMU を有効にした共通レポート `0x05` にモーション値が入る。VIIPER v0.10.0 の `0x09` はボタンとスティックのみ。ホストのポーリング時点の最新状態を返すため、入力側の全標本がゲームに届く保証はない。

### 物理量とホストでの換算

Bridge の出力はデバイス座標で、角速度のフルスケールは ±2000 度/秒、加速度は ±8 g とする。前者は Steamworks の `InputMotionData_t.rotVel` の尺度に基づく実装上の選択。Steam の内部での USB 生データ変換係数は未確認。

[SDL の Switch 2 受信実装](https://github.com/libsdl-org/SDL/blob/b3280307b6e1feaf0a0759c9c9e963dc795fb2eb/src/joystick/hidapi/SDL_hidapi_switch2.c) では共通レポートのデバイス XYZ を X、Z、−Y に並べ替え、加速度には 8 g、角速度にはタイムスタンプの観測結果に応じて 34.8 または 40 rad/s を使用する。したがって Bridge 側で SDL の並べ替えを追加すると二重変換になる。SDL の係数は Steam の係数を確定する根拠には使えない。

## 再現試験

`cargo test --locked -p jc2-output` でモックの入出力、全ボタン、スティック範囲、失敗時の解除、終了時のニュートラルを検査する。

実際のサーバーを使う試験では、`JC2_TEST_VIIPER` をハッシュ確認済みの VIIPER v0.10.0 実行ファイルの絶対パスに設定する。

```powershell
cargo test --locked -p jc2-output --test viiper_protocol native_viiper_three_stream_smoke -- --ignored --exact
```

Windows ドライバー接続をモックで置き換え、ループバックで起動したサーバーにテスト用の USB/IP ホストから接続する。USB の識別子、IMU 有効化後の `0x05`、`0x09`、ニュートラルへの遷移を HID GET_REPORT で検査する。入力例は A、ZL、十字上、Home、C、左右で異なるスティック、符号付きの 6 軸を含む。Linux x64 の配布バイナリ（SHA-256 `cdc0bfa2a4e045e693f80d476f697d24e5b6dbadf27fe4c8b1b47d42a98dd4fd`）でこの試験に合格した。

未実施の実機試験では Steam のコントローラー設定で一台の機器を確認し、静止時の偏りと既知の角度を各軸で回転したときの符号・積分量を記録する。さらに入力を保持したままプリセットを切り替えて、二重入力、押しっぱなし、解除漏れがないことを確認する。
