# Joy-Con 2 Bridge v0.1.0-rc.5

Windows 11 x64 用プレリリース。通常は末尾が `-setup.exe` のインストーラーを使ってください。旧版のエンジンを停止してから上書き更新できます。ZIP 版も同梱ファイルの配置を維持してください。

## 変更点

- 新規設定は左右をまとめた Switch 2 Pro Controller 出力。旧設定はキーとマウスのまま移行します。**Output → Switch 2 Pro → Apply changes** で切り替えます。VIIPER 0.10.0 の起動引数も修正しました。
- **Optical mouse** は左をゲームパッド、右を光学マウスにします。**Keys & mouse** は任意のキーとクリックの割り当て、感度を名前付きで保存できます。
- **Controllers** から 3 秒の静止校正と任意の接続時の自動微調整を利用できます。実験的な地磁気校正は初期状態で無効です。地磁気を照準には加えません。
- 保存した右の静穏候補 14 区間で校正直後の残留角速度が平均的に低下しました。固定値を別ログに持ち越した場合は RC4 の方が良好でした。P0 の探索拡張はオフライン診断専用です。

[操作手順](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.5/docs/setup.md) · [校正](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.5/docs/research/calibration.md) · [比較](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.5/docs/research/accuracy.md) · [出力仕様](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.5/docs/research/pad.md)

## 検証範囲

Steam Input 向けの機種は Switch 2 Pro（057e:2069）です。初代 Switch Pro の USB プロトコル、振動転送は未対応。実機での Steam 認識・軸・倍率、左右の UB500 接続、磁気通知と G600 の共存は NOT_RUN です。仮想デバイスのプロトコル試験は模擬ホストを使用します。

アプリとセットアップ EXE は未署名です。配布元と SHA256SUMS を確認してください。同梱ドライバーは上流の署名済みファイルを変更せず使用します。ドライバーと UB500 の変更は GUI から対象を確認して実行します。対象の通常 Bluetooth 接続が切れるため別経路の入力機器を確保してください。
