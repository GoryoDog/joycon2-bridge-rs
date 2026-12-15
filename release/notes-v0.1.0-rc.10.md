# Joy-Con 2 Bridge v0.1.0-rc.10

Windows 11 x64 向けのプレリリースです。片側の入力が止まったときの復旧を改善し、Steam Input 向けに初代 Joy-Con (L) と (R) 互換の仮想機器を追加しました。

## 更新手順

1. **Stop** で停止し、アプリを閉じて **-setup.exe** で上書きしてください。設定済みの WinUSB と VIIPER はそのまま使えます。
2. **Both controllers** で起動し、**Output → Joy-Con pair → Paired gyro** で **Prefer right**（既定）、**Prefer left**、**Independent** から選び、変更した場合は **Apply changes** を押します。以前の Pro 設定は Joy-Con pair に移行します。
3. Steam のコントローラ設定で左右の Joy-Con を結合します。優先側の角速度と加速度を両機器に送り、入力が途絶えた場合は残った側を使います。Independent は左右個別です。ボタンとスティックは常に左右別です。

## 通信と診断

通常の入力が 3 秒途絶えた場合は、その側の通知再開を一度試してから再接続します。保持中の入力は既定で 500 ms 後に解放します。地磁気入力が無効なら追加の通知を購読しません。**Diagnostics** には左右の受信数に加えて、直近の切断理由・経過時刻と切断回数が残ります。

## 検証範囲

仮想 Joy-Con 出力は実験的です。模擬 USB ホストで両機器の応答を試験しました。Windows 実機での長時間接続、Steam による認識と結合、ジャイロの軸・感度、G600 との共存は未確認です。初代にない C ボタンと振動転送には対応していません。IMU の 3 枠には同じ最新値を入れます。アプリとインストーラーは未署名です。配布元と SHA256SUMS を確認してください。

[セットアップ](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.10/docs/setup.md) · [変更内容](https://github.com/GoryoDog/joycon2-bridge-rs/compare/v0.1.0-rc.9...v0.1.0-rc.10)
