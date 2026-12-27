$ErrorActionPreference='Continue'
function H($t){ "`n=== $t" }
H os; Get-CimInstance Win32_OperatingSystem | fl Caption,BuildNumber,OSArchitecture
H uac; Get-ItemProperty HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System | fl EnableLUA,ConsentPromptBehaviorAdmin,FilterAdministratorToken
whoami; whoami /groups | findstr /i "Label Admin"; "session $((Get-Process -Id $PID).SessionId)"
H explorer; Get-Process explorer,sihost,ApplicationFrameHost -ea 0 | ft Name,Id,SessionId
H wt; Get-AppxPackage *Terminal* | fl Name,Version,InstallLocation,SignatureKind
H classes
foreach($c in '2EACA947-7F5F-4CFA-BA87-8F7FBEEFBE69','E12CFF52-A866-4C77-9A90-F570A7AA2C6B'){ "$c packaged=$(Test-Path "Registry::HKEY_CLASSES_ROOT\PackagedCom\ClassIndex\{$c}")" }
"iface3 packaged=$(Test-Path 'Registry::HKEY_CLASSES_ROOT\PackagedCom\InterfaceIndex\{6F23DA90-15C5-4203-9DB0-64E73F1B1B00}')"
H startup; reg query 'HKCU\Console\%%Startup'
H catalog
$null=[Windows.ApplicationModel.AppExtensions.AppExtensionCatalog,Windows.ApplicationModel.AppExtensions,ContentType=WindowsRuntime]
foreach($n in 'com.microsoft.windows.console.host','com.microsoft.windows.terminal.host'){ try{ $op=[Windows.ApplicationModel.AppExtensions.AppExtensionCatalog]::Open($n).FindAllAsync(); Start-Sleep 2; "$n $($op.Status)"; $op.GetResults() | % { $_.Package.Id.FamilyName+' '+$_.DisplayName } }catch{ "$n $_" } }
H tools; Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin' -Filter makeappx.exe -Recurse -ea 0 | % FullName; cargo --version; rustc -vV | findstr host
exit 0
