param($part)
$ErrorActionPreference='Continue'
function Say($t){ Write-Output "`n=== $t" }
$here=$PSScriptRoot; $D='C:\defterm'
New-Item $D -ItemType Directory -Force | Out-Null; icacls $D /grant 'Everyone:(OI)(CI)F' | Out-Null
$P="$D\probe.exe"; Copy-Item "$here\target\release\probe.exe" $P
$C1='D1935937-0244-4C06-A6F6-B9BF94000001'; $C2='D1935937-0244-4C06-A6F6-B9BF94000002'
$OC='{2EACA947-7F5F-4CFA-BA87-8F7FBEEFBE69}'; $WT='{E12CFF52-A866-4C77-9A90-F570A7AA2C6B}'
$S='HKCU:\Console\%%Startup'
function Choose($con,$term){ New-Item $S -Force | Out-Null; Set-ItemProperty $S DelegationConsole $con; Set-ItemProperty $S DelegationTerminal $term }
function RegClass($hive,$id){ $k="${hive}:\Software\Classes\CLSID\{$id}\LocalServer32"; New-Item $k -Force | Out-Null; Set-ItemProperty $k '(default)' "`"$P`" serve $id" }
function Unclass($hive,$id){ Remove-Item "${hive}:\Software\Classes\CLSID\{$id}" -Recurse -Force -ea 0 }
function Shot($name){ Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $b=[Windows.Forms.Screen]::PrimaryScreen.Bounds; $m=New-Object Drawing.Bitmap $b.Width,$b.Height; $g=[Drawing.Graphics]::FromImage($m); $g.CopyFromScreen(0,0,0,0,$m.Size); $m.Save("$D\$name.png") }
$names='cmd','OpenConsole','WindowsTerminal','conhost','probe'
function Try-It($title,[switch]$medium,[scriptblock]$before,$wait=9){
  Say $title; Remove-Item "$D\log.txt","$D\bridge.*" -ea 0
  $old=(Get-Process $names -ea 0).Id
  if($before){ & $before; Start-Sleep 1 }
  if($medium){ & $P medium 'cmd.exe /k rem probe' } else { Start-Process cmd.exe '/k rem probe' }
  Start-Sleep 3
  Get-Process $names -ea 0 | ? { $_.Id -notin $old } | % { "  new process: $($_.Name) $($_.Id) window='$($_.MainWindowTitle)'" }
  Get-Process WindowsTerminal -ea 0 | % { "  terminal process: $($_.Id) window='$($_.MainWindowTitle)' new=$($_.Id -notin $old)" }
  $script:n++; Shot "try$script:n"
  Start-Sleep $wait
  if(Test-Path "$D\log.txt"){ Get-Content "$D\log.txt" } else { '  (probe never called)' }
  Get-Process $names -ea 0 | ? { $_.Id -notin $old } | Stop-Process -Force -ea 0
  Start-Sleep 1
}

if($part -eq 'handoff'){
RegClass HKCU $C1; Choose $OC "{$C1}"
Try-It 'T0 control: MEDIUM program, class in HKCU' -medium
Try-It 'T2 ELEVATED program, class in HKCU only'
Choose $OC $WT
Try-It 'T1 ELEVATED program, Windows Terminal selected' -wait 1
Try-It 'T1m MEDIUM program, Windows Terminal selected' -medium -wait 1
Unclass HKCU $C1; RegClass HKLM $C1; Choose $OC "{$C1}"
Try-It 'T3 ELEVATED program, class in HKLM'
Try-It 'T4 ELEVATED program, class in HKLM, MEDIUM server already running' -before { & $P medium "$P serve $C1" }
Try-It 'T5 ELEVATED program, class in HKLM, bridged into MEDIUM process' -before { & $P medium "$P bridge" }
Unclass HKLM $C1
exit 0 }

Say 'package: self-signed sparse'
$kit=(Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\makeappx.exe').DirectoryName
$pub='CN=DeftermProbe'
$cert=New-SelfSignedCertificate -Type Custom -Subject $pub -KeyUsage DigitalSignature -CertStoreLocation Cert:\CurrentUser\My -TextExtension '2.5.29.37={text}1.3.6.1.5.5.7.3.3','2.5.29.19={text}'
function Pack($publisher,$out){ $m="$D\m-$out"; Copy-Item "$here\pkg" $m -Recurse; (Get-Content "$m\AppxManifest.xml" -Raw).Replace('PUBLISHER',$publisher) | Set-Content "$m\AppxManifest.xml" -Encoding UTF8; & "$kit\makeappx.exe" pack /o /nv /d $m /p "$D\$out.msix" | select -Last 2 }
Pack $pub signed; & "$kit\signtool.exe" sign /fd SHA256 /sha1 $cert.Thumbprint "$D\signed.msix" | select -Last 2
'- signed but certificate not trusted:'; try{ Add-AppxPackage "$D\signed.msix" -ExternalLocation $D -ea Stop; 'installed' }catch{ "$($_.Exception.Message)".Split("`n")[0] }
Export-Certificate -Cert $cert -FilePath "$D\c.cer" | Out-Null; Import-Certificate -FilePath "$D\c.cer" -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
'- certificate trusted:'; try{ Add-AppxPackage "$D\signed.msix" -ExternalLocation $D -ea Stop; 'installed' }catch{ $_.Exception.Message }
Get-AppxPackage DeftermProbe | fl PackageFullName,SignatureKind,Status

Say catalog
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null=[Windows.ApplicationModel.AppExtensions.AppExtensionCatalog,Windows.ApplicationModel.AppExtensions,ContentType=WindowsRuntime]
$as=[System.WindowsRuntimeSystemExtensions].GetMethods() | ? { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' } | select -First 1
$lt=[System.Collections.Generic.IReadOnlyList[Windows.ApplicationModel.AppExtensions.AppExtension]]
foreach($n in 'com.microsoft.windows.console.host','com.microsoft.windows.terminal.host'){ $t=$as.MakeGenericMethod($lt).Invoke($null,@([Windows.ApplicationModel.AppExtensions.AppExtensionCatalog]::Open($n).FindAllAsync())); $null=$t.Wait(8000); $t.Result | % { "$n : $($_.Package.Id.FamilyName) '$($_.DisplayName)'" } }

Choose $OC "{$C2}"
Try-It 'T7m MEDIUM program, packaged class' -medium
Try-It 'T7 ELEVATED program, packaged class (files in a user-writable folder)'
Try-It 'T7b ELEVATED program, packaged class, bridged into MEDIUM process' -before { & $P medium "$P bridge" }

Say 'Settings list'
Choose $OC $WT
Start-Process 'ms-settings:developers'; Start-Sleep 9
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$A=[Windows.Automation.AutomationElement]; $T=[Windows.Automation.TreeScope]; $all=[Windows.Automation.Condition]::TrueCondition
Shot settings1
$win=$A::RootElement.FindAll($T::Children,$all) | ? { $_.Current.Name -match 'Settings' } | select -First 1
if($win){ $e=$win.FindAll($T::Descendants,$all); $e | ? { $_.Current.Name } | % { "$($_.Current.ControlType.ProgrammaticName) | $($_.Current.Name)" } | select -Unique -First 90
 foreach($c in ($e | ? { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.ComboBox' })){ "combo: $($c.Current.Name)"; try{ $c.SetFocus(); $c.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern).Expand(); Start-Sleep 2; Shot "combo-$($c.Current.Name -replace '\W','')"; $c.FindAll($T::Descendants,$all) | % { "   item: $($_.Current.Name)" }; $c.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern).Collapse() }catch{ "   $_" } } } else { 'no settings window'; $A::RootElement.FindAll($T::Children,$all) | % { $_.Current.Name } }
Remove-AppxPackage (Get-AppxPackage DeftermProbe).PackageFullName

Say 'package: unsigned, -AllowUnsigned'
Pack 'CN=DeftermProbe, OID.2.25.311729368913984317654407730594956997722=1' unsigned
try{ Add-AppxPackage "$D\unsigned.msix" -ExternalLocation $D -AllowUnsigned -ea Stop; 'installed' }catch{ $_.Exception.Message }
Get-AppxPackage DeftermProbe | fl PackageFullName,SignatureKind,Status
exit 0
