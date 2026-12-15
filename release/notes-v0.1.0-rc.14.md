# Joy-Con 2 Bridge v0.1.0-rc.14

Windows 11 x64 プレリリース。接続が不安定なときの復帰処理と、多数の入力を受けたときの仮想 Joy-Con 出力を変更しました。

- Stop 中に **Diagnostics → Record controller input locally** をオンにすると、次の通常起動または試験の最初から記録します。生入力は captures に別途保存します。共有時はまず trial-*.jsonl だけを使用してください。
- 0x05 通知を接続直後と通常入力中などに分けて集計し、静止ジャイロの推定時刻を記録します。試験の通信条件は維持しています。

- 保存した接続先への再試行を早めました。通知を一度無効にする処理をやめ、通知の再設定に応答がない場合も入力の復帰や Bluetooth の切断通知を待ちます。
- Joy-Con pair の入力を仮想 HID のキューへ直接送ります。ボタンの押し離しは引き続きキューで保持します。
- **Stop → Controllers → Connection setup · WinUSB → Set up button wake** で通常ボタンによる復帰を設定できます。選んだ側の **Register** を押してから 30 秒以内に SYNC を長押しします。**Joy-Con 2 に復帰先を書き込むため Switch 2 の登録が置き換わる場合があります。** 本体へ戻すときは本体に装着してください。通常起動時に登録は行いません。
- **Diagnostics → Start 200 Hz trial** に受信強度、入力変化数、受信・出力の遅延と共通入力のエラーを追加しました。途中停止でも記録が残ります。

上書き前に Stop で停止してアプリを終了してください。アプリとインストーラーは未署名です。SHA256SUMS をご確認ください。実機での登録、通常ボタンでの復帰、長時間の安定性は未確認です。

[登録手順](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.14/docs/setup.md#button-wake) · [短時間確認](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.14/docs/trial.md)
