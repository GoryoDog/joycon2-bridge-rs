# Joy-Con 2 Bridge v0.1.0-rc.8

Windows 11 x64 向けのプレリリースです。更新時は **Stop** でエンジンを停止し、アプリを閉じて **-setup.exe** で上書きします。設定済みの UB500 は WinUSB のまま使用できます。

## 接続と自動復帰

- UB500 の RTL8761BU 初期化で、HCI バージョンとリビジョンの判定値が逆になっていた問題を修正しました。未対応の組み合わせでは読み取った値を表示します。
- **Find controller** を左右独立の **Scan & auto-connect** に変更しました。両方をオンにし、各 Joy-Con 2 の SYNC ボタンをランプが流れるまで長押しします。同じ側の候補が複数ある場合は **Bluetooth controller** で選びます。左右と仮想出力の設定がそろうと、自動で保存して接続を開始します。
- 切断すると、その側の入力を解除し、エンジンが自動で再スキャンします。元のアドレスと種別が一致する Joy-Con 2 が接続可能になると再接続を試みます。もう片側は動作を続けます。GUI を閉じてもエンジンは待機を続け、**Stop** で終了します。

[セットアップ](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.8/docs/setup.md) · [待機画面の例（モック）](https://github.com/GoryoDog/joycon2-bridge-rs/blob/v0.1.0-rc.8/docs/design/ub500/scanning-normal.png) · [変更内容](https://github.com/GoryoDog/joycon2-bridge-rs/compare/v0.1.0-rc.7...v0.1.0-rc.8)

## 検証範囲

アプリとインストーラーは未署名です。配布元と SHA256SUMS を確認してください。初期化、候補の選択、再スキャンと入力解除は模擬試験です。実機での UB500 と Joy-Con 2 の接続・復帰、仮想デバイス作成、Steam Input、G600 との共存は未検証です。
