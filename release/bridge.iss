; Inno Setup 6. Package only the freshly unpacked, hash-checked runtime ZIP.
[Setup]
AppId={{1AD80443-8EE2-4768-B349-56A1CC10666B}
AppName=Joy-Con 2 Bridge
AppMutex=Global\GoryoDog.JoyCon2Bridge.Active
AppVersion={#BridgeVersion}
AppPublisher=GoryoDog
AppSupportURL=https://github.com/GoryoDog/joycon2-bridge-rs/issues
DefaultDirName={autopf}\Joy-Con 2 Bridge
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
WizardStyle=modern
OutputDir={#Destination}
OutputBaseFilename=joycon2-bridge-{#BridgeVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
UninstallDisplayIcon={app}\joycon2-bridge.exe
CloseApplications=no
RestartApplications=no
InfoBeforeFile=install-notice.txt

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Joy-Con 2 Bridge"; Filename: "{app}\joycon2-bridge.exe"

[Run]
Filename: "{app}\joycon2-bridge.exe"; Description: "{cm:LaunchProgram,Joy-Con 2 Bridge}"; Flags: postinstall nowait skipifsilent runasoriginaluser; Check: MayLaunch

[CustomMessages]
english.OutputFailed=Bridge files were installed, but VIIPER output setup did not finish. Check the setup account and retry Set up output devices in Controllers for details.
japanese.OutputFailed=アプリの配置は完了しましたが、VIIPER の仮想出力を設定できませんでした。インストールしたアカウントを確認し、Controllers の Set up output devices で再試行して詳細を確認してください。
english.OutputRestart=Restart Windows before using VIIPER output.
japanese.OutputRestart=VIIPER の仮想出力を使用する前に Windows を再起動してください。
english.Options=Remove Joy-Con 2 Bridge
japanese.Options=Joy-Con 2 Bridge のアンインストール
english.Restore=Restore managed UB500 adapters and remove Bridge virtual devices
japanese.Restore=管理対象の UB500 を Bluetooth に戻し、Bridge の仮想デバイスを削除する
english.Detail=Connect the original adapters to the same ports. RC3 or earlier bindings need manual restoration first. Shared driver packages stay installed.
japanese.Detail=対象の UB500 を元の USB ポートに接続してください。RC3 以前に切り替えた機器は先に手動で復元してください。共有ドライバーは残ります。
english.Keep=Keep settings, logs and recordings for %1
japanese.Keep=%1 の設定・ログ・記録を残す
english.Scope=Only recognized Bridge files in this account's default folder are eligible. Clearing the first box removes only the program and keeps all data.
japanese.Scope=削除対象はこのアカウントの既定フォルダーにある Bridge のファイルのみです。上の復元をオフにすると、アプリだけを削除し、データも残します。
english.Remove=Uninstall
japanese.Remove=アンインストール
english.CancelAction=Cancel
japanese.CancelAction=キャンセル
english.ConfirmErase=Permanently delete this account's Bridge settings, logs and recognized recordings? This cannot be undone.
japanese.ConfirmErase=このアカウントの設定・ログ・Bridge が記録したデータを削除しますか？元に戻せません。
english.Blocked=Uninstall stopped. The application is still installed.
japanese.Blocked=アンインストールを中断しました。アプリ本体は残っています。
english.CheckState=Stop the engine, close Bridge, then retry with the original setup account.
japanese.CheckState=エンジンを停止してアプリを閉じ、セットアップ時と同じアカウントで再試行してください。
english.CheckOutput=Virtual device removal could not be verified. Stop output, check ownership and run driver inspect under the original account.
japanese.CheckOutput=仮想デバイスの削除を確認できません。出力を停止し、セットアップしたアカウントで driver inspect と所有記録を確認してください。
english.CheckRadio=Reconnect the managed UB500 adapters to their original ports. Restart Windows if needed and check Restore Bluetooth before retrying.
japanese.CheckRadio=対象の UB500 を元のポートに接続してください。必要に応じて Windows を再起動し、Restore Bluetooth で確認してから再試行してください。
english.Reboot=Restart Windows and repeat the uninstall to verify device changes.
japanese.Reboot=Windows を再起動してから、もう一度アンインストールして復元結果を確認してください。
english.CheckFiles=Personal data cleanup is incomplete. Close open files and check permissions or links in the data folder before retrying.
japanese.CheckFiles=データ削除が完了していません。ファイルを閉じ、保存先のアクセス権やリンクを確認してから再試行してください。
english.Repair=The cleanup program could not be verified or run. Reinstall the same version and retry.
japanese.Repair=復元プログラムを確認または実行できません。同じバージョンを再インストールして再試行してください。

[Code]
var
  RestoreDevices, KeepData: TNewCheckBox;
  OutputResult: Integer;

function MayLaunch: Boolean;
begin
  Result := OutputResult = 0;
end;

function ProvisionOutput: Integer;
var
  Helper, Viiper, Args: String;
  Code: Integer;
begin
  Result := 11;
  Helper := ExpandConstant('{app}\joycon2-bridge.exe');
  Viiper := ExpandConstant('{app}\viiper.exe');
  if CompareText(GetSHA256OfFile(Helper), '{#AppHash}') <> 0 then Exit;
  if CompareText(GetSHA256OfFile(Viiper), '{#ViiperHash}') <> 0 then Exit;
  { A different UAC account would own the ledger and orphan the user's configuration. }
  Args := 'check-install-profile "' + ExpandConstant('{localappdata}') + '"';
  if not ExecAsOriginalUser(Helper, Args, ExpandConstant('{sys}'), SW_HIDE, ewWaitUntilTerminated, Code) then Exit;
  if Code <> 0 then Exit;
  if not Exec(Helper, 'driver setup --installer', ExpandConstant('{sys}'), SW_HIDE, ewWaitUntilTerminated, Code) then Exit;
  if (Code = 0) or (Code = 13) then Result := Code;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep <> ssPostInstall then Exit;
  if ExpandConstant('{param:SKIPOUTPUT|0}') = '1' then begin
    Log('VIIPER output setup explicitly skipped');
    Exit;
  end;
  try
    OutputResult := ProvisionOutput;
  except
    OutputResult := 11;
  end;
  Log(Format('VIIPER output setup result %d', [OutputResult]));
  if (OutputResult = 0) or WizardSilent then Exit;
  if OutputResult = 13 then
    MsgBox(CustomMessage('OutputRestart'), mbInformation, MB_OK)
  else
    MsgBox(CustomMessage('OutputFailed'), mbError, MB_OK);
end;

function GetCustomSetupExitCode: Integer;
begin
  Result := OutputResult;
end;

procedure ChangeRestore(Sender: TObject);
begin
  if not RestoreDevices.Checked then KeepData.Checked := True;
  KeepData.Enabled := RestoreDevices.Checked;
end;

procedure AddNote(Form: TSetupForm; Y: Integer; Text: String);
var
  Note: TNewStaticText;
begin
  Note := TNewStaticText.Create(Form);
  Note.Parent := Form;
  Note.AutoSize := False;
  Note.WordWrap := True;
  Note.SetBounds(ScaleX(38), ScaleY(Y), ScaleX(460), ScaleY(60));
  Note.Caption := Text;
end;

function ChooseCleanup(var Devices, Purge: Boolean): Boolean;
var
  Form: TSetupForm;
  Proceed, Back: TNewButton;
begin
  Result := False;
#if VER >= EncodeVer(6, 6, 0)
  Form := CreateCustomForm(520, 242, True, True);
#else
  Form := CreateCustomForm;
  Form.ClientWidth := ScaleX(520);
  Form.ClientHeight := ScaleY(242);
#endif
  try
    Form.Caption := CustomMessage('Options');
    RestoreDevices := TNewCheckBox.Create(Form);
    RestoreDevices.Parent := Form;
    RestoreDevices.SetBounds(ScaleX(18), ScaleY(14), ScaleX(490), ScaleY(24));
    RestoreDevices.Caption := CustomMessage('Restore');
    RestoreDevices.Checked := True;
    AddNote(Form, 42, CustomMessage('Detail'));
    KeepData := TNewCheckBox.Create(Form);
    KeepData.Parent := Form;
    KeepData.SetBounds(ScaleX(18), ScaleY(102), ScaleX(490), ScaleY(24));
    KeepData.Caption := FmtMessage(CustomMessage('Keep'), [GetUserNameString]);
    KeepData.Checked := True;
    RestoreDevices.OnClick := @ChangeRestore;
    AddNote(Form, 130, CustomMessage('Scope'));
    Proceed := TNewButton.Create(Form);
    Proceed.Parent := Form;
    Proceed.SetBounds(ScaleX(244), ScaleY(198), ScaleX(144), ScaleY(30));
    Proceed.Caption := CustomMessage('Remove');
    Proceed.ModalResult := mrOk;
    Back := TNewButton.Create(Form);
    Back.Parent := Form;
    Back.SetBounds(ScaleX(396), ScaleY(198), ScaleX(106), ScaleY(30));
    Back.Caption := CustomMessage('CancelAction');
    Back.ModalResult := mrCancel;
    Back.Cancel := True;
    Back.Default := True;
    if Form.ShowModal <> mrOk then Exit;
    Devices := RestoreDevices.Checked;
    Purge := Devices and (not KeepData.Checked);
    Result := True;
    if Purge then
      Result := MsgBox(CustomMessage('ConfirmErase'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
  finally
    Form.Free;
  end;
end;

function RunCleanup: Integer;
var
  Devices, Purge: Boolean;
  Helper, Args: String;
  Code: Integer;
begin
  Result := -1;
  Devices := True;
  Purge := False;
  if UninstallSilent then
    Purge := ExpandConstant('{param:PURGEDATA|0}') = '1'
  else if not ChooseCleanup(Devices, Purge) then
    Abort;
  if not Devices then begin
    Result := 0;
    Exit;
  end;
  Helper := ExpandConstant('{app}\joycon2-bridge.exe');
  if not FileExists(Helper) then Exit;
  if CompareText(GetSHA256OfFile(Helper), '{#AppHash}') <> 0 then Exit;
  Args := 'uninstall-cleanup';
  if Purge then Args := Args + ' --purge-data';
  if Exec(Helper, Args, ExpandConstant('{sys}'), SW_HIDE, ewWaitUntilTerminated, Code) then
    Result := Code;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
  Reason: String;
begin
  if CurUninstallStep <> usUninstall then Exit;
  try
    Code := RunCleanup;
  except
    Abort;
  end;
  Log(Format('Bridge cleanup result %d', [Code]));
  if Code = 0 then Exit;
  case Code of
    10: Reason := 'CheckState';
    11: Reason := 'CheckOutput';
    12: Reason := 'CheckRadio';
    13: Reason := 'Reboot';
    14: Reason := 'CheckFiles';
  else
    Reason := 'Repair';
  end;
  if not UninstallSilent then
    MsgBox(CustomMessage('Blocked') + #13#10 + CustomMessage(Reason), mbError, MB_OK);
  Abort;
end;
