Choose $OC "{$C2}"
Try-It 'I1 normal program' -wait 7
Try-It 'I2 program run as administrator' -runas -wait 7
Try-It 'I3 program run as administrator, normal server already running' -runas -wait 7 -before { & $P serve $C2 }
Try-It 'I4 program run as administrator, bridged to a normal process' -runas -wait 7 -before { & $P bridge }
