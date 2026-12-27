# 在「UAC 會拆權杖」的管理員帳號裡執行（一般權限的那一半）
& $P who 'inner (as launched)'; Start-Process $P "who inner-runas" -Verb RunAs; Start-Sleep 2
Get-Content "$D\log.txt"
try{ Add-AppxPackage -RegisterByFamilyName -MainPackage Microsoft.WindowsTerminal_8wekyb3d8bbwe -ea Stop }catch{ "$_" }
(Get-AppxPackage Microsoft.WindowsTerminal).PackageFullName
RegClass HKCU $C1; Choose $OC "{$C1}"
Try-It 'S0 normal program, class in HKCU'
Try-It 'S1 program run as administrator, class in HKCU' -runas
Choose $OC "{$C2}"
Try-It 'S2 program run as administrator, class in HKLM' -runas
Try-It 'S3 program run as administrator, class in HKLM, normal server already running' -runas -before { & $P serve $C2 }
Try-It 'S4 program run as administrator, class in HKLM, bridged into a normal process' -runas -before { & $P bridge }
