# Joy-Con 2 Bridge v0.1.0-rc.11

Windows 11 x64 向けのプレリリースです。地磁気の自動校正によって接続直後に操作が止まる問題に対処しました。

- 自動校正は通常入力と並行して届いた地磁気データだけを使います。共通通知が届かない場合も操作を継続し、校正値は変更しません。手動の Magnetometer では従来通りその側の入力が一時停止します。
- **Diagnostics** に左右ごとの **Input rate**（通常入力の実測 Hz）と **BLE interval**（接続間隔）を表示します。レートの集計は約 1 秒ごとに更新し、入力失効や再接続の際は計測し直します。接続間隔の要求値は 7.5 ms のままです。
- Joy-Con pair とジャイロの優先設定はそのまま使用できます。**Stop** を押し、アプリを閉じて **-setup.exe** で上書きしてください。設定済みの WinUSB と VIIPER の再設定は不要です。

切断が続く場合は一度 **Stop → Controllers → Motion calibration → Magnetic input · experimental** をオフにし、**Apply changes → Start** で比較してください。通常のジャイロは引き続き使えます。

アプリとインストーラーは未署名です。配布元と SHA256SUMS を確認してください。入力の継続とレート計算は模擬試験で確認しました。実機の長時間接続、Steam Input による認識や G600 との共存は未確認です。

[セットアップ](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.11/docs/setup.md) · [変更内容](https://github.com/GoryoDog/joycon2-bridge-rs/compare/v0.1.0-rc.10...v0.1.0-rc.11)
