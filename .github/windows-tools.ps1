# Functions of the Windows workflow (workflows/windows.yml): Studio's window, keys and screenshots.
New-Item -ItemType Directory -Force shots | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
function Shot($name) {
  $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $i = [System.Drawing.Bitmap]::new($b.Width, $b.Height)
  $g = [System.Drawing.Graphics]::FromImage($i)
  try { $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size); $i.Save("$pwd\shots\$name.png") }
  catch { Write-Warning "No screenshot: $_" }
  $i
}
function Studio { Get-Process rhubarbhmi-studio -ErrorAction SilentlyContinue }
# Waits for the window with this title. An error dialog has another one.
function Wait-Title($like) {
  foreach ($n in 1..60) {
    $t = (Studio).MainWindowTitle
    if ($t -like $like) { return "Window: $t" }
    Start-Sleep 1
  }
  Shot 'failed' | Out-Null
  throw "No window '$like'. Processes: $((Studio).Count), title: '$t'"
}
function Wait-End {
  foreach ($n in 1..15) { if (-not (Studio)) { return }; Start-Sleep 1 }
  Shot 'failed' | Out-Null
  throw 'It does not close'
}

function Close-Studio {
  (Studio).CloseMainWindow() | Out-Null
  Wait-End
}

# Opens a copy of an example as a double-click does, and brings the window to the front
function Open-Example($example, $name) {
  $file = "$env:RUNNER_TEMP\$name.hmiproj"
  Copy-Item "examples/$example.hmiproj" $file
  Start-Process $file
  Wait-Title "*($name.hmiproj) - RhubarbHMI Studio"
  Start-Sleep 4
  $script:shell = New-Object -ComObject WScript.Shell
  if (-not $shell.AppActivate((Studio).Id)) { throw 'The window does not come to the front' }
  Start-Sleep 1
}

function Send-Keys($keys, $times = 1) {
  foreach ($n in 1..$times) { $shell.SendKeys($keys); Start-Sleep -Milliseconds 500 }
}
