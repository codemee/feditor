Remove-Item "$D\log.txt" -ea 0
try{ Add-AppxPackage -RegisterByFamilyName -MainPackage Microsoft.WindowsTerminal_8wekyb3d8bbwe -ea Stop }catch{ "$_" }
Ask 'normal half'
Start-Process $P 'create "elevated half" 2EACA947-7F5F-4CFA-BA87-8F7FBEEFBE69' -Verb RunAs; Start-Sleep 4
Get-Content "$D\log.txt"
