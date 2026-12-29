# Quest Proで旧型VIVE Facial Trackerを使う

[iza-42版](https://github.com/iza-42/wireless-usb-hub-for-quest) v0.2.0（2951456）から派生した、旧型 **0bb4:0321** 1台専用のAndroid USB/IPサーバーです。Quest ProのUSB-Cに接続したトラッカーをWi-Fi経由でWindowsに転送します。root、VirtualHere、独自ドライバー、署名検証の無効化は不要です。

目とまばたきはVirtual Desktop、口と舌はSRanipal経由でVRCFTに渡す構成を想定しています。このアプリが扱うのはUSB転送だけです。Quest Pro、usbip-win2 0.9.8.1、SRanipal、VRCFTの組み合わせと60fpsの維持は実機未検証です。

## まず使うには

[GitHub Actions](https://github.com/kakunpc/wireless-usb-hub-for-quest/actions) で **mainブランチ** の同じ成功runのArtifactsから **quest-desktop-windows-x64** と **quest-usbip-apk** をダウンロードして展開します。Windows側で使うのは `quest-desktop.exe` だけです。通常の接続操作にターミナル、別起動の中継、Apple Bonjourは必要ありません。旧CLI版は互換用に残しています。

### 初回

1. Windows x64 PCとQuest Proを信頼できる同じプライベートLANにつなぎます。PCのネットワークがパブリックの場合、Windows側は自動発見・広告を開始しません。アプリはネットワーク設定やファイアウォール規則を変更しません。
2. Windowsで通常権限でEXEを開きます。「検証済み」の場合は導入済みなので次へ進みます。「未導入」のときだけ「初回セットアップ」を押します。**復元ポイントを先に作成することを推奨します。すべてのUSB 3.0ハブが再起動するため、転送・録音・通話などを終了してください。** 警告を確認し、UACと公式インストーラーの画面に従います。既定の導入先とClientを維持し、完了後は手動でWindowsを再起動してEXEを開き直します。再起動を自動実行しません。
3. QuestにAPKを一度導入して開き、トラッカーをUSB-Cに接続します。既存のデバッグ版とは署名鍵が異なる場合があります。初期設定ではUSBを挿しても起動しません。
4. WindowsのPC表示名を確認します。Questの「PCを選択」でその名前とIDを選び「初回ペアリングを待つ」を押します。120秒以内にWindowsでQuest名を選び「初回登録」を押します。**両画面のPCとQuestの照合値をそれぞれ全桁比較し、両方一致した場合だけ両側で承認**してください。別の人から届いた照合値や名前だけで承認しないでください。
5. Questで登録したPCと転送方式を選び「共有開始」を押してカメラとUSBの許可を与えます。Windowsで登録済みQuestと同じ方式を選び「接続」を押します。一覧が旧型トラッカー1台だけの場合に公式クライアントで接続します。
6. まず非圧縮で確認し、その後停止してLZ4とZstandardを比較します。通常接続は全方式でQuest→PCの中継データを計測します。転送量の比は圧縮レコードヘッダー込みで、TLSとネットワークのヘッダーを含みません。

### 上書き更新とペアリングの維持

**通常利用にはmainの quest-usbip-apk 内の quest-usbip.apk を使ってください。** 以前のCIデバッグ版の一時鍵は残っていないため、初回移行だけ旧アプリをアンインストールし、設定・登録をやり直します。PC側の古いQuest登録も該当分だけ削除してください。以後は同じ署名の新しいAPKを上書きインストールし、アプリデータは消さないでください。ADBを使う場合は `adb install -r quest-usbip.apk` です。署名エラー時は削除する前に取得元と版を確認してください。

forkのmainは専用ジョブでActions Secret `QUEST_ANDROID_SIGNING` を使用し、署名後に公開証明書SHA-256 `e7a215c13ddb6673693af63bf055f405212e95218ebd472b35ed61d6cb504c75` と照合します。applicationIdは com.questusbip、versionCodeは1000＋ワークフロー実行番号です。ワークフローの新規作成・改名時は番号の逆行に注意してください。PRの test-only-disposable-apk は使い捨て署名です。unsigned-input は署名前の中間ファイルです。どちらも通常の更新には使いません。署名鍵の保管先はActions Secretsのみです。削除・置換・リポジトリ喪失で同じ署名による更新ができなくなるので、書き込み権限とワークフロー変更を厳格に管理してください。

### 自動待機とVRCFT連携（両方とも初期値OFF）

1. 手動接続を確認したら切断しQuestで共有停止します。Questで登録済みPCと方式を選び「選択したPCに自動待機する」を有効にします。設定直後は「共有開始」、次回からはアプリ起動または旧型トラッカーのUSB接続で待ち受けます。USBの起動先選択や権限確認が出たら許可してください。Quest本体の電源投入だけでは開始しません。
2. WindowsではEXEを自分だけが書き込める固定フォルダーに置き、登録済みQuestを選び「VRCFT連携を有効化」を押します。確認すると現在のユーザーのログイン時起動（HKCUのRun、QuestUsbIpVrcft）に同じEXEの --watch を登録し、その場でも監視を始めます。管理者権限やサービスは使いません。監視は同じWindowsセッションの VRCFaceTracking.exe を約3秒ごとに調べ、起動時にGUIを開きます。プロセス名は開始の合図だけで、接続には登録鍵と相互TLSが必要です。
3. VRCFT実行中、選択した登録IDの共有中広告を約5秒ごとに確認し、広告の方式で接続します。手動IP欄は空、平文モードはOFFにします。通信エラー後は前の処理が終了してから約5秒後に再試行します。Wi-Fi変更、USB抜去時もQuestは通知付きサービスで再待機します。障害検知、OSスリープ、権限要求、探索やドライバー処理にかかる時間は別です。mDNS遮断時は両側でUDP探索を再実行してください。許可拒否・強制終了後は手動操作が必要です。
4. Windowsの「切断」は次のVRCFT起動まで自動接続を一時停止します。VRCFT終了時は自動で開始した接続だけを切断します。手動接続は自動復旧の対象外です。GUIを閉じても連携監視は残ります。EXEの移動・更新前は連携を解除し、数秒待ってからGUIを閉じてください。更新後に再度有効化します。Questの「共有停止」は次の起動・再挿入まで有効です。完全に止めるには両側の自動設定を解除します。
5. 実機では両方の起動順、Virtual Desktopへの画面切替、Wi-Fi切断・DHCP変更、USB抜き差し、手動停止後の再接続抑止、VRCFT再起動、APK上書き後の登録維持を確認してください。Horizon OSのバックグラウンド制限やUSB関連付けにより、アプリを自分で開く必要がある場合があります。

### 2回目以降と終了（手動モード）

- 両アプリを開き、Questで登録済みPCを選び「共有開始」、Windowsで登録済みQuestを選び「接続」を押します。DHCPでIPが変わっても鍵が同じなら再登録不要です。通信中にネットワークが変わったら停止して再探索します。自動接続はしません。
- 登録は各側で個別に削除します。再インストール、鍵変更、片側だけの登録成功時は共有を止め、双方の旧登録を削除して照合し直してください。旧版の保存IPは登録に使いません。
- 「切断」またはWindowsの閉じるボタンで自分の接続を終了します。USB/IPポートが消え、Questが停止表示になることを確認します。接続前の待機も終える場合はQuestで「共有停止」を押してください。広告も止めるには両アプリを閉じます。USB抜去やWi-Fi変更後は再度共有を開始します。
- 公式CLIが応答しない、ポートを特定できない、識別情報が変わった場合は、他機器を切断しないため番号だけでdetachしません。Quest側で共有を停止してください。外部ツールによる同時操作やプロセス強制終了は避けてください。通常終了時に再照合しますが、公式CLIの照合と切断は別操作です。
- 導入キャンセル・失敗時は「再確認」を押します。別版、別フォルダー、署名不一致、ドライバー残存などの状態では上書きや削除をしません。既存環境を維持し、導入元・版・再起動の要否を確認してください。アップデート機能はありません。

### ドライバーと配布元

[公式usbip-win2 v.0.9.8.1](https://github.com/vadimgrn/usbip-win2/releases/tag/v.0.9.8.1) の **USBip-0.9.8.1-x64.exe**（26,083,632バイト）を未改変で内包します。配布GUI自体は未署名です。内包するインストーラーのAuthenticode署名とドライバーカタログの署名は別々に検査します。署名検証やセキュアブートを無効化しないでください。

| 検査対象 | 固定値・確認事項 |
| --- | --- |
| インストーラー SHA-256 | `38cad6d4432b52d5bb9409d9ad03b72fdffc4ada4cd3a48fbeca1a2752a8518a` |
| 発行者 | Cloudyne Systems (Scheibling Consulting AB) ／ 証明書の拇印 `9AC56B6C76141395D74FFF6652818376E80B9C95` |
| usbip2_filter.cat、usbip2_ude.cat | Microsoft Windows Hardware Compatibility Publisher。各SHA-256とINF・SYS名は[ビルド時検査](scripts/verify_package.py)を参照 |
| 導入済みの判定 | 公式のアンインストール情報、既定のProgram Files配下、両ドライバーの登録、[usbip.exeとlibusbip.dllの公式パッケージ内ハッシュ](relay/desktop/driver.ps1)、CLIの署名を確認 |

[公式セットアップのソース](https://github.com/vadimgrn/usbip-win2/blob/v.0.9.8.1/userspace/innosetup/setup.iss)には以前のインストールを自動削除する処理があります。GUIは既存環境を検出したらセットアップを開始しません。未導入時のみ明示同意の後、専用一時フォルダーに新規展開してファイルをロックし、署名・ハッシュと未導入状態を再確認してから公式セットアップだけに昇格を要求します。[Inno Setupオプション](https://jrsoftware.org/ishelp/topic_setupcmdline.htm)は `/TYPE=compact /NORESTART /RESTARTEXITCODE=3010 /NOCLOSEAPPLICATIONS` です。USBハブの再起動や、公式セットアップによるVC++ランタイム導入は別途発生し得ます。

[usbip-win2のBSD 2-Clause全文](relay/desktop/USBIP-LICENSE.txt)と圧縮ライブラリ、Rustの依存ライセンスはGUIの「ライセンス」から確認できます。署名されたパッケージ内の各ソフトウェアにはそれぞれの提供条件が適用されます。

### 登録が失敗した場合

- APKとEXEは同じrunのものに揃えてください。旧版とは初回登録の完了確認が異なります。Questで「初回ペアリングを待つ」を押し、PCで「初回登録」を押したらQuestに戻って両方の照合値を確認します。画面切替中も登録開始から最大120秒、照合画面は最大70秒待機します。アプリ終了・停止時は中止します。
- P1はTCP接続拒否、P2/Q2はTLSの確立失敗、P3は登録応答前の切断、Q3は登録済みまたは選択したPCと鍵の不一致、Q4は登録要求の受信失敗です。P4の場合は端末間通信を確認します。
- 新規のQuest鍵は[AndroidのTLS署名要件](https://developer.android.com/reference/android/security/keystore/KeyGenParameterSpec.Builder#setDigests(java.lang.String...))に合わせて生成します。Questに旧登録が残っている間は旧鍵を維持します。旧鍵でTLSに失敗し続ける場合に限り、全PCとの再登録が必要になることを確認してから、Quest側の旧登録をすべて手動で削除し、アプリを完全終了して再起動します。PC側では該当する古いQuestの登録だけを削除して、新しいIDと照合してください。片側にしか登録がない場合も該当する登録を削除して再試行します。

### PCが見つからない場合

1. 同じrunのペアを使用し、両画面で「再探索」。登録済みの「検出待ち」は現在の到達を意味しません。PCでは対象NIC、広告要求、件数を、QuestではWi-FiのIPv4、広告登録、名前解決のエラーを確認します。広告要求が成功しても相手への到達は保証されません。
2. Windowsは[ネットワークプロファイル](https://learn.microsoft.com/en-us/powershell/module/netconnection/get-netconnectionprofile)がPrivateまたはDomainAuthenticatedで、PreferredのプライベートIPv4を持つNICだけを使用します。VPN経由やPublicの場合、複数NICの経路、PowerShellの制限、ファイアウォールでアプリのUDP 5353通信が遮断されていないかを確認します。公衆LANをPrivateに変更したり防御を無効にしたりしないでください。
3. **両方で「UDP探索 60秒」**を押します。同一サブネット（/16〜/30）に限りPCからUDP 3243にブロードキャストしQuestが応答します。IP総当たりは行いません。発見後も鍵の確認が必要です。
4. 緊急時はQuestの「一覧にないPCからの登録を待つ」を選んで登録待機し、WindowsだけでQuestのIPv4を入力できます。登録済みなら登録を選んだまま宛先を手入力します。ゲストWi-Fiの端末分離、VPNのLAN禁止、TCP 3242遮断時には手入力でもつながりません。信頼できる端末間通信可能なLANで再試行してください。

### 発見と認証

Questは[Android NsdManager](https://developer.android.com/develop/connectivity/wifi/use-nsd)、Windowsは[mdns-sd](https://docs.rs/mdns-sd/0.23.1/mdns_sd/)を使用します。Windows GUIはOS標準のWin32コントロールをRustから呼び、ブラウザーや別のGUIランタイムを同梱しません。通常権限での確認にはWindows PowerShellを非表示で使い、ユーザーのプロファイルは読み込みません。

旧版はVPN等が既定経路だとWi-Fiを見落とすことがあり、[AndroidのNSD](https://developer.android.com/reference/android/net/nsd/NsdManager)で機種・OSによって必要になるマルチキャスト受信ロックも未取得でした。Wi-Fiを列挙し、探索中にロックを取得し、解決を直列化します。Horizon OSの個別端末での原因は未確定です。

mDNSの _qusb-pc._tcp と _qusb-hmd._tcp（v=2、modes=012、TCP 3242）で名前、証明書ID、状態、方式を公開します。安定IDにより同じLAN上で端末を識別できるため、表示名に個人情報を含めないでください。名前・IP・広告は偽装可能です。初回照合は各証明書のSHA-256の先頭16桁を表示します。登録後は両側で証明書全体のSHA-256を固定し、接続ごとにTLS 1.3で双方の秘密鍵の所持を確認します。秘密鍵は[Android Keystore](https://developer.android.com/privacy-and-security/keystore)とWindowsの[ユーザー別DPAPI](https://learn.microsoft.com/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)で保護します。Windowsは %LOCALAPPDATA%\\QuestUsbIp に保存します。登録は各32件までです。

## 転送方式

通常GUIは全方式でQuestのTCP 3242を使い、Windows側だけ127.0.0.1の一時ポートで標準USB/IPに戻します。TLS内の開始要求は QT、版2、方式1バイト（0 非圧縮、1 LZ4、2 Zstd、4 登録専用）です。認証失敗時に平文接続へ切り替えません。

**以下の表は旧CLI互換の平文モード専用です。**

| Questの選択 | Questの待受 | 既存CLIでusbipに渡す宛先 |
| --- | --- | --- |
| 非圧縮（初期値） | TCP 3240 | QuestのIPv4 |
| LZ4（低遅延） | TCP 3241 | 中継の127.0.0.1 |
| Zstandard（高速設定） | TCP 3241 | 中継の127.0.0.1 |

選択は開始時に保存されます。切り替えるときは一度停止します。圧縮はUSB/IPのバイト列を可逆変換します。画質設定やフレームレートは変更しませんが、処理負荷、無線の混雑、パケットロスで遅延や欠落が生じる可能性があります。実機で比較して選んでください。

## 共有範囲と制約

- 通常は登録済みPCを1台選び、明示的に共有します。互換モードのみPCのIPv4を入力し平文共有を承認します。CAMERAとhorizonos.permission.USB_CAMERAを使用します。録音権限は使いません。
- 旧CLI互換の[標準USB/IP](https://docs.kernel.org/usb/usbip_protocol.html)にはこの構成で暗号化も暗号学的な認証もありません。映像や制御データは平文で流れます。許可PCは機器を直接操作できます。IPv4の一致だけでは端末の本人性を確認できず、DHCP再割り当て、同一NAT配下、通信の盗聴・改ざんに注意が必要です。VID/PIDも機器の真正性を証明しません。
- 旧CLI互換ではQuestのWi-FiのプライベートIPv4で選択した方のTCPポートだけを待ち受けます。TCP接続の成立自体は防げません。accept直後に送信元を照合し、不一致ならUSB/IP要求を読む前に閉じます。信頼できる隔離LANでPCのIPを予約し、ルーターのポート転送や公衆Wi-Fiは使わないでください。未設定、ホスト名、IPv6、先頭ゼロ付き表記、ループバック等では起動しません。
- 共有中は画面を離れてもフォアグラウンドサービスが動きます。機器一覧の取得だけなら待機を継続します。手動モードはインポート後の切断、USB取り外し、共有停止で終了します。自動待機を有効にした場合のみ再試行します。PCの突然の電源断は検出まで時間がかかります。初期通信は5秒、インポート後は120秒の受信待ちタイムアウトがあります。待機を終えるときも「共有停止」を押してください。
- **ファームウェア更新は必ずPCへのUSB直結で行ってください。** ベンダー制御要求は転送されます。更新コマンドを識別して遮断する機能はありません。更新モード等の別IDは共有対象外です。

- 旧CLIの圧縮トンネルも平文です。XXH32は偶発的な破損の検出用で認証機能はありません。信頼できるPC上でのみ中継を使ってください。PCの他のローカルプロセスもloopbackに接続できます。機器情報と映像はUSB/IP接続相手以外に送らず、ファイル保存しません。中継が表示するのは宛先、方式、統計とエラーです。

## ソースからAPKとWindows版を生成

JDK 17とAndroid SDKを用意し、ANDROID_HOMEを設定します。SDKのライセンスを確認して以下を実行します。Gradle 8.7、AGP 8.5.2、arm64-v8a、minSdk 29、targetSdk 32です。PowerShell 7とtarで、リポジトリのルートから先に依存ソースを展開します。中継をビルドする場合はRust stable（x86_64-pc-windows-msvc）とVisual StudioのC++ビルドツール、Windows SDKが必要です。

```powershell
pwsh -File ./scripts/codecs.ps1
# GUI版ではPython 3とWindows標準の署名検証も使用
pwsh -File ./scripts/usbip.ps1
pwsh -File ./scripts/notices.ps1
cargo build --locked --release --manifest-path relay/Cargo.toml --features desktop --bins
# GUIの出力は relay/target/release/quest-desktop.exe
# 中継の出力は relay/target/release/quest-relay.exe
& "$env:ANDROID_HOME\cmdline-tools\latest\bin\sdkmanager.bat" "platforms;android-34" "build-tools;34.0.0" "ndk;26.3.11579264" "platform-tools"
Get-FileHash .\gradle\wrapper\gradle-wrapper.jar -Algorithm SHA256
# 下記のJARハッシュと一致することを確認
.\gradlew.bat --no-daemon assembleDebug
& "$env:ANDROID_HOME\platform-tools\adb.exe" install -r .\app\build\outputs\apk\debug\app-debug.apk
```

[Gradle公式チェックサム](https://gradle.org/release-checksums/)の8.7 Wrapper JARは `cb0da6751c2b753a16ac168bb354870ebb1e162e9083f116729cec9c781156b8` です。配布ZIPのSHA-256はgradle-wrapper.propertiesに固定しています。Linuxでも先に `pwsh -File ./scripts/codecs.ps1` を実行し、`./gradlew --no-daemon assembleDebug` を使用します。Actionsの成功した実行からもArtifactsの `quest-usbip-apk`、`quest-desktop-windows-x64` と `quest-relay-windows-x64` を取得できます。ローカルのassembleDebugは開発用のデバッグ署名です。中継は署名なしのユーザー空間CLIです。署名鍵が異なるAPKは上書きできません。通常の更新はmainの配布物を使用してください。

### 依存ソース

[scripts/codecs.ps1](scripts/codecs.ps1) が公式ソースのSHA-256を検証してからvendorに展開します。APKと中継は同じソースをコンパイルします。外部の圧縮DLLは不要です。クリーンな作業ツリーでビルドし、vendorの内容は編集しないでください。

- [LZ4 1.12.0](https://github.com/lz4/lz4/releases/tag/v1.12.0) lib/lz4.c はBSD-2-Clause。
- [Zstandard 1.6.0](https://github.com/meta/zstd/releases/tag/v1.6.0) の圧縮・展開と同梱xxHashはBSDライセンスを選択。配布時は[ライセンス原文](app/src/main/assets/THIRD_PARTY.txt)を同梱します。
- Rustのビルド時だけ使うcc、find-msvc-tools、shlexはMITまたはApache-2.0。バージョンとチェックサムは[Cargo.lock](relay/Cargo.lock)を参照してください。

## 実機確認の順序（GUIと従来CLIの比較）

1. **PC直結**　旧型トラッカーをWindowsに直接接続し、デバイスマネージャーのハードウェアIDとSRanipalで口・舌が反応することを確認します。必要な更新はここで済ませ、機器を外します。
2. **Quest Pro**　開発者モードでAPKを導入し、名前で初回登録します。Questにトラッカーを接続し、アプリでPCを指定して開始します。許可PCとUSBパス、接続待ちの表示を確認します。対象外USB機器では許可ダイアログも共有も発生しないことを確認します。
3. **Windows**　上記GUIだけで3方式を順番に試し、デバイスマネージャーで機器を確認します。比較のため既存CLIを使う場合だけ、GUIから切断して閉じ、次の操作を行います。まずQuestで旧CLI互換の平文モードと非圧縮を選んでください。以下のIPはQuest側の例です。busidは一覧の0bb4:0321の行に合わせます。別PCからは一覧が取得できないこと、許可PCではデバイスマネージャーに対象が現れ、QuestがPC接続中になることを確認します。

   ```powershell
   usbip list -r 192.168.1.30
   usbip attach -r 192.168.1.30 -b 1-2
   usbip port
   ```

   **圧縮接続**　直結モードの確認後はdetachし、QuestでLZ4かZstandardを選択してもう一度開始します。許可PCには引き続きPCのLAN側IPv4を指定します。Windows中継の配布フォルダーで次を実行します。Zstandardの場合だけ末尾の `lz4` を `zstd` に変えます。

   ```powershell
   .\quest-relay.exe 192.168.1.30 lz4
   ```

   中継を開いたまま別のPowerShellで次を実行します。busidはlistに表示された番号に読み替えてください。

   ```powershell
   usbip list -r 127.0.0.1
   usbip attach -r 127.0.0.1 -b 1-2
   usbip port
   ```

   方式の不一致や破損時は切断し、非圧縮には切り替えません。中継が起動できなければローカルの3240を他のプロセスが使用していないか確認します。中継は一覧取得後も待機します。終了はdetach後に中継の画面でCtrl+Cです。

4. **VRCFT**　Virtual Desktopで目のトラッキングを有効にし、VRCFTでVirtual Desktop EyeとSRanipal Expressionを併用します。目・まばたきと口・舌を別々に動かして入力を確認します。同じ部位への二重入力を避けます。
5. **連続稼働**　PC有線LAN、Quest専用に近いWi-Fi環境でVirtual Desktopと併用し、30分以上、映像の欠落、表情の停止、再接続、発熱、電池消費を記録します。400×400 YUY2 60fpsの映像だけで毎秒19.2 MB（153.6 Mbps）です。USB/IPやVR映像の分も余裕が必要です。実際の解像度とフレームレートはPCのUVCキャプチャ統計等で確認してください。カメラを占有する場合はSRanipalと別に測定します。
6. **終了と復帰**　GUI版は「切断」を押します。CLI版は`usbip port` で番号を確認し `usbip detach -p <番号>` を実行します。停止表示とQuestの待受ポートの閉鎖を確認します。再度開始してlistからやり直し、USB抜去・Wi-Fi切断・共有停止でも復帰を確認します。再挿入後はbusidが変わる場合があります。

### 実機測定

同じPC、アクセスポイント、Virtual Desktopのビットレート、トラッカーの設定と動作で3方式を比較します。最初にPC直結で基準を取り、各方式でウォームアップ後に同じ時間だけ計測します。無線側の実効帯域はルーターの端末別統計等で確認してください。映像やUSBパケットの保存は不要です。目・口・舌の追従、フレーム欠落、Virtual Desktopのネットワーク遅延、Questの温度・消費電力、PCのCPUとメモリも記録します。

中継は方向別にデータ処理時（約2秒間隔）と終了時にセッション累計を表示します。rawは元のUSB/IPバイト数、wireはトンネルヘッダー込みのバイト数、ratioはwire/raw、Mbpsは開始からの平均wire帯域です。local_codecはPC側の圧縮または展開と検査の累計経過時間です。Questの処理時間や往復遅延は含みません。

## 自動検証と設計上の上限

Windowsでは上記ソース準備後に `pwsh -File ./tests/driver.ps1` と `cargo test --locked --release --manifest-path relay/Cargo.toml --features desktop` を実行します。セットアップはモックのみです。RustのループバックTLSで同一IPの異なる鍵を拒否し、3方式で合成データを往復比較します。実機ではDHCP更新、同名PC、VPN、登録解除、再起動、探索遮断とUDP再探索も確認してください。GUIテストはウィンドウを非表示で作成し、デバイスやドライバーを使わずに操作の有効・無効を確認します。CIでは整形とClippyも実行します。実際のUACとインストール、LAN上の相互探索、QuestとWindowsのUSB接続およびVRでの精度・遅延は別途手動で検証してください。

Linuxで上記ソースを展開し、JDK 17、Clang、compiler-rt、Linux USBヘッダー、RustとCargoを用意してルートで `bash tests/run.sh` を実行します。JavaのIP・機器判定、実際のTCPソケットを使った拒否・一覧・インポート・切断・再起動、模擬ioctlによるISO異常値、分割送信失敗、unlinkを検査します。CはASan/UBSanを有効にします。実際のUSBカーネルドライバー、Androidの権限画面やスループットはテスト対象外です。

同時に処理する接続は1件、インポート後は単調時計の1秒区間あたり最大16,384コマンド、1転送4 MiB、保留128要求・合計32 MiBまでです。ISOは最大1024パケットを128個ずつ分割し、重複しない範囲を検証してからusbfsに渡します。IN応答では各パケットの実データを詰め、元のoffsetを返します。不正要求や上限超過時は接続を終了します。

Cargoがある場合、Rust中継とCの模擬サーバーをloopbackで接続し、非圧縮・LZ4・Zstdの一覧、import、IN/OUT、unlinkの応答をバイト単位で比較します。Windowsの `cargo test --locked --release --manifest-path relay/Cargo.toml` はLinux専用の模擬サーバーを除く境界値・破損・RAW・TCP分割結合と途中切断を検証します。

## 圧縮トンネル v1

USB/IPを双方向のバイトストリームとして扱います。TCPの読み取り境界とUSB転送境界は独立です。各方向で順序を保ち、レコードが揃い次第転送します。後続データを待ってまとめる処理や無制限のキューはありません。

| オフセット | バイト数 | 内容（整数はビッグエンディアン） |
| --- | ---: | --- |
| 0 | 4 | ASCII QUSB |
| 4 | 4 | バージョン1、方式（1=LZ4、2=Zstd）、RAWフラグ（0/1）、予約0 |
| 8 | 4 | 復元長と格納長、各2バイト |
| 12 | 4 | 方向別の連番。接続ごとに0から始め32ビットで巡回 |
| 16 | 4 | 復元データのXXH32（seed 0） |
| 20 | 4 | 格納データのXXH32（先頭20バイトのXXH32をseedとする） |
| 24 | 可変 | RAW、LZ4ブロックまたはZstd単一フレーム（レベル−1） |

格納長と復元長は1〜16,384バイト、展開比は最大1,024倍です。辞書は使いません。Zstdのウィンドウも16 KiBまでです。64バイト未満、圧縮で縮まらない場合や展開比上限を超える場合はRAWです。方式はRAWでも検査します。トンネルの各受信側は1秒区間あたり65,536レコード・復元後256 MiBまでに制限します。1セッション、各方向に固定長の平文・通信バッファと圧縮器の作業領域を確保します。Questの転送ループは処理中のI/Oを5秒で打ち切ります。中継は部分読み書きのタイムアウトを1秒、処理期限を5秒として各I/Oの前後で確認します。アイドル時の中継の読み取り上限は125秒です。

## 合成ベンチマーク（TLSを含まない従来方式）

Linuxで依存ソースの展開後に `bash tests/bench.sh` を実行します。以下はWindows上のDocker、Ubuntu 24.04、x86_64、Clang 18.1.3、-O3での1回の測定です。**Quest Proや実際のカメラの測定値ではありません。**

400×400 YUY2の合成12フレームを繰り返し、各条件で600フレーム（192,000,000バイト）を処理して全バイトを照合しました。階調は輝度に2ビットの疑似ノイズを加えたパターンです。乱数は全バイトを疑似乱数化した比較用入力です。帯域は60fps換算で、トンネルヘッダーを含みUSB/IP・TCP/IP・無線ヘッダーは除きます。

| 入力 | 方式 | 格納バイト | Mbps | 圧縮 µs/フレーム | 展開 µs/フレーム | CPU 1コア換算 | 最大RSS KiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 階調 | 非圧縮 | 192000000 | 153.600 | 3.68/5.78/35.32 | 2.73/2.76/17.98 | 0.053% | 4992 |
| 階調 | LZ4 | 136531300 | 109.225 | 661.96/765.98/1596.88 | 134.67/166.08/239.20 | 4.796% | 5184 |
| 階調 | Zstd | 110577700 | 88.462 | 856.08/1081.38/10465.32 | 262.33/362.41/4589.40 | 6.726% | 5568 |
| 乱数 | 非圧縮 | 192000000 | 153.600 | 4.13/9.57/17.96 | 2.67/2.85/14.16 | 0.057% | 4992 |
| 乱数 | LZ4 | 192288000 | 153.830 | 65.20/86.08/295.43 | 47.85/66.48/229.71 | 0.694% | 5184 |
| 乱数 | Zstd | 192288000 | 153.830 | 73.18/95.14/263.93 | 47.33/63.15/243.10 | 0.738% | 5568 |

各時間は平均/p95/最大です。非圧縮欄はメモリコピーの参考値です。CPUは圧縮・展開・照合を同じプロセスで行ったCPU時間を10秒分の映像で割った値です。RSSは入力生成領域を含む各プロセスのピークです。実際のパケット分割、通信待ち、無線負荷、Questの温度によって結果は変わります。特にランダム入力ではRAWに付くヘッダー分だけ帯域が増えました。
