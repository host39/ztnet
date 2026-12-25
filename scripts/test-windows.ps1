# Installs ZTNET on this Windows computer and checks it with real connections (docs/windows.md):
#
# - the installer sets up the service; a blocked app reaches nothing on the internet but still
#   this computer, a limited one reaches only its sites, any other app everything;
# - a subdomain that nothing looked up before opens through the DNS answers of Windows;
# - Activity names the app and the site; an app's update to its next version folder stays blocked;
# - the rules hold while the service is killed or stopped, and nothing listed opens more;
# - a backup comes back after the rules are gone;
# - the block holds through an update: the old uninstaller as a setup of another version starts it,
#   a cancel there, and the setup after it;
# - with the official Tailscale app and a Headscale server on this computer: joining, the connect
#   switch, pausing on a trusted network, connecting there with Pause At Home off, and resuming;
# - the uninstaller leaves no service and no filter.
#
#   pwsh scripts/test-windows.ps1 <ZTNET setup.exe> <headscale.exe> [folder for screenshots]
#
# Changes the computer: run it on a throwaway one, as administrator. It needs the internet,
# python and openssl.
param(
  [Parameter(Mandatory)] [string] $Setup,
  [Parameter(Mandatory)] [string] $Headscale,
  [string] $Screens = ''
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

$TailscaleVersion = '1.106.6'
$work = Join-Path $env:TEMP "ztnet-test-$PID"
$apps = Join-Path $work 'apps'
$ztnet = "$env:ProgramFiles\ZTNET\ztnet.exe"
$data = "$env:ProgramData\ZTNET"
New-Item -ItemType Directory -Force $apps | Out-Null
$started = @()
$failed = @()

function Ok($what) { Write-Host "ok: $what" }
# Goes on after a failure, so one run tells about all of them.
function Fail($what) {
  Write-Host "FAILED: $what"
  $script:failed += $what
}
function Check($what, [bool] $right) { if ($right) { Ok $what } else { Fail $what } }
# Runs a check until it holds.
function Wait-For($what, [scriptblock] $check, $seconds = 30) {
  $end = (Get-Date).AddSeconds($seconds)
  do {
    if (& $check) { return Ok $what }
    Start-Sleep -Milliseconds 500
  } while ((Get-Date) -lt $end)
  Fail $what
}
# An app of its own: Windows tells programs apart by their files.
function New-App($path) {
  $file = Join-Path $apps $path
  New-Item -ItemType Directory -Force (Split-Path $file) | Out-Null
  Copy-Item "$env:SystemRoot\System32\curl.exe" $file
  # The long name, as Windows names the program; TEMP can hold a short one.
  (Get-Item $file).FullName
}
function Reaches($app, $url, $more = @()) {
  & $app --noproxy '*' -s -o NUL --connect-timeout 5 -m 10 @more $url
  $LASTEXITCODE -eq 0
}
function Ztnet {
  $out = & $ztnet @args 2>&1 | Out-String
  if ($LASTEXITCODE -ne 0) { Fail "ztnet $args`: $out" }
  $out
}
# A session that is not at the screen has to confirm each change.
function Rule {
  $out = Ztnet firewall @args
  if ($out -match 'confirm') { Ztnet firewall confirm | Out-Null }
}
function Refused($what, $arguments) {
  $out = & $ztnet @arguments 2>&1 | Out-String
  Check "$what is refused ($($out.Trim()))" ($LASTEXITCODE -ne 0)
}
# One request of the desktop app about the network.
function Ask($request) {
  $name = 'ProtectedPrefix\Administrators\ZTNET\network'
  $pipe = [IO.Pipes.NamedPipeClientStream]::new('.', $name, 'InOut', 'None', 'Impersonation')
  $pipe.Connect(5000)
  $line = [Text.Encoding]::UTF8.GetBytes(($request | ConvertTo-Json -Compress) + "`n")
  $pipe.Write($line, 0, $line.Length)
  $answer = [IO.StreamReader]::new($pipe).ReadLine() | ConvertFrom-Json
  $pipe.Dispose()
  if (-not $answer.ok) { Fail "$($request.op): $($answer.error)" }
  $answer.result
}
function Filters {
  $file = Join-Path $work 'filters.xml'
  netsh wfp show filters file=$file | Out-Null
  @(Select-String -Path $file -Pattern '<name>ZTNET: ').Count
}

try {
  $blocked = New-App 'blocked.exe'
  $limited = New-App 'limited.exe'
  $free = New-App 'free.exe'
  $chat = New-App 'chat\app-1.0.0\chat.exe'
  foreach ($app in $blocked, $limited, $free, $chat) {
    Check "$(Split-Path $app -Leaf) reaches the internet before" (Reaches $app 'https://example.com')
  }

  Start-Process $Setup '/S' -Wait
  Check 'the installer sets up the service' ((Get-Service ZTNET).Status -eq 'Running')
  Check 'no rule, no filter' ((Filters) -eq 0)
  Ztnet firewall status | Write-Host

  Rule block $blocked
  Rule limit $limited example.com github.com 1.1.1.1/32
  Rule block $chat
  Check 'the rules are filters' ((Filters) -gt 0)
  Check 'a blocked app reaches no site' (-not (Reaches $blocked 'https://example.com'))
  Check 'a blocked app reaches no address' (-not (Reaches $blocked 'https://1.1.1.1'))
  Check 'an app without a rule reaches everything' (Reaches $free 'https://www.wikipedia.org')
  Wait-For 'a limited app reaches its site' { Reaches $limited 'https://example.com' }
  Check 'a limited app reaches its address' (Reaches $limited 'https://1.1.1.1')
  Check 'a limited app reaches nothing else' (-not (Reaches $limited 'https://www.wikipedia.org'))
  Check 'a limited app reaches no other address' (-not (Reaches $limited 'https://9.9.9.9'))
  # The first try may come before Windows has told about its answer.
  Wait-For 'a new subdomain of a site opens by itself' { Reaches $limited 'https://api.github.com' } 10

  $web = Start-Process python '-m http.server 8099 --bind 127.0.0.1' -PassThru -WindowStyle Hidden
  $started += $web
  Wait-For 'a blocked app still reaches this computer' { Reaches $blocked 'http://127.0.0.1:8099' }

  $activity = Ztnet firewall activity
  Write-Host $activity
  Check 'Activity names the blocked app' ($activity.Contains($blocked) -and $activity -match 'app blocked')
  Check 'Activity names the site' ($activity -match 'wikipedia\.org\).*not in sites')

  $next = New-App 'chat\app-1.1.0\chat.exe'
  Wait-For 'the next version of a blocked app is blocked too' {
    -not (Reaches $next 'https://example.com')
  }

  Refused 'Skip Exit Node' @('firewall', 'allow', $free, '--skip-exit')
  Refused 'a program that is not there' @('firewall', 'block', 'C:\missing\app.exe')
  $package = Get-AppxPackage |
    Where-Object { $_.InstallLocation -like "*\SystemApps\$($_.PackageFamilyName)" } |
    Where-Object { Get-ChildItem $_.InstallLocation -Filter *.exe } | Select-Object -First 1
  if ($package) {
    Rule block $package.PackageFamilyName
    Ztnet firewall reset $package.PackageFamilyName | Out-Null
    Ok "a packaged app has a rule ($($package.PackageFamilyName))"
  }

  # A user without administrator rights, as members are.
  $probe = Join-Path $work 'member.txt'
  $command = "cmd /c `"`"$ztnet`" firewall status > `"$probe`" 2>&1`""
  runas /trustlevel:0x20000 $command | Out-Null
  Start-Sleep 3
  if (Test-Path $probe) { Write-Host "without administrator rights: $(Get-Content $probe -Raw)" }

  $service = (Get-CimInstance Win32_Service -Filter "Name='ZTNET'").ProcessId
  Stop-Process -Id $service -Force
  Check 'a killed service leaves the block' (-not (Reaches $blocked 'https://example.com'))
  Check 'a killed service opens nothing' (-not (Reaches $limited 'https://www.wikipedia.org'))
  Wait-For 'Windows starts the service again' { (Get-Service ZTNET).Status -eq 'Running' }
  Wait-For 'the site is open again' { Reaches $limited 'https://example.com' }

  Stop-Service ZTNET
  Check 'a stopped service leaves the block' (-not (Reaches $blocked 'https://example.com'))
  Start-Service ZTNET
  Rule off
  Check 'off enforces nothing' ((Reaches $blocked 'https://example.com') -and (Filters) -eq 0)
  Rule on
  Check 'on enforces the rules again' (-not (Reaches $blocked 'https://example.com'))

  # The official client, checked by its signature, and a server for it.
  $msi = Join-Path $work 'tailscale.msi'
  Invoke-WebRequest "https://pkgs.tailscale.com/stable/tailscale-setup-$TailscaleVersion-amd64.msi" -OutFile $msi
  $signature = Get-AuthenticodeSignature $msi
  Check 'the Tailscale installer is signed' ($signature.Status -eq 'Valid' -and
    $signature.SignerCertificate.Subject -match 'O="?Tailscale')
  Start-Process msiexec "/i `"$msi`" /quiet TS_NOLAUNCH=true" -Wait
  # Headscale takes a path with a drive letter as one below the folder of this file.
  $config = Join-Path $work 'headscale.yaml'
  $folder = $work.Replace('\', '/')
  @"
server_url: http://127.0.0.1:8080
listen_addr: 127.0.0.1:8080
metrics_listen_addr: 127.0.0.1:9090
grpc_listen_addr: 127.0.0.1:50443
noise:
  private_key_path: noise_private.key
prefixes:
  v4: 100.64.0.0/10
  v6: fd7a:115c:a1e0::/48
  allocation: sequential
derp:
  server:
    enabled: true
    region_id: 999
    region_code: hub
    region_name: Hub
    stun_listen_addr: 127.0.0.1:3478
    private_key_path: derp_server_private.key
    automatically_add_embedded_derp_region: true
    ipv4: 127.0.0.1
  urls: []
  paths: []
  auto_update_enabled: false
database:
  type: sqlite
  sqlite:
    path: db.sqlite
dns:
  magic_dns: true
  base_domain: tailnet.example
  override_local_dns: false
unix_socket: $folder/headscale.sock
disable_check_updates: true
"@ | Set-Content $config
  $hub = Start-Process $Headscale "-c `"$config`" serve" -PassThru -WindowStyle Hidden `
    -RedirectStandardError "$work\headscale.log" -RedirectStandardOutput "$work\headscale.out"
  $started += $hub
  Wait-For 'the server runs' { Reaches $free 'http://127.0.0.1:8080/health' }
  & $Headscale -c $config users create sam | Out-Null
  $key = (& $Headscale -c $config preauthkeys create --user 1 -o json | ConvertFrom-Json).key
  Check 'the server has a key' ([bool] $key)

  $state = { (Ask @{ op = 'state' }).network.state }
  Wait-For 'the Tailscale service answers' { (& $state) -in 'NoState', 'NeedsLogin' }
  Ask @{ op = 'join'; server = 'http://127.0.0.1:8080'; token = $key; device = 'windows' } | Out-Null
  Wait-For 'the device joins with a token' { (& $state) -eq 'Running' } 60
  $network = (Ask @{ op = 'state' }).network
  Write-Host ($network | ConvertTo-Json -Depth 5)
  Check 'it has an address and a name' ($network.ipv4 -like '100.64.*' -and $network.device -eq 'windows')
  Start-Sleep 5
  Check 'it stays connected with no window open' ((& $state) -eq 'Running')
  Ztnet down | Out-Null
  Wait-For 'the switch disconnects' { (& $state) -eq 'Stopped' }
  Ztnet up | Out-Null
  Wait-For 'the switch connects' { (& $state) -eq 'Running' }
  Check 'a blocked app stays blocked on the network' (-not (Reaches $blocked 'https://example.com'))

  # A stand-in for the router's web page.
  $router = Join-Path $work 'router'
  openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 2 -subj '/CN=router' `
    -keyout "$router.key" -out "$router.crt" 2>&1 | Out-Null
  $hash = openssl x509 -in "$router.crt" -pubkey -noout | openssl pkey -pubin -outform der -out "$router.der" 2>&1
  $pin = 'sha256//' + [Convert]::ToBase64String(
    [Security.Cryptography.SHA256]::HashData([IO.File]::ReadAllBytes("$router.der")))
  $serve = "s_server -accept 8443 -key `"$router.key`" -cert `"$router.crt`" -www -quiet"
  $page = Start-Process openssl $serve -PassThru -WindowStyle Hidden
  $started += $page
  Start-Sleep 2
  Ztnet trusted add Home --any-ssid --check 127.0.0.1:8443 | Out-Null
  Wait-For 'it pauses on a trusted network' { (& $state) -eq 'Stopped' }
  $trusted = (Ask @{ op = 'state' }).trusted
  Check 'it says where it paused' ($trusted.paused -eq 'Home')
  Check 'the pin is the one openssl computes' ($trusted.networks[0].pin -eq $pin)
  Ztnet up | Out-Null
  Check 'the switch on at home stays paused' ((Ask @{ op = 'state' }).trusted.paused -eq 'Home')
  Ztnet trusted off | Out-Null
  Wait-For 'Pause At Home off connects at home' { (& $state) -eq 'Running' }
  Ztnet down | Out-Null
  Ztnet trusted on | Out-Null
  Ztnet trusted off | Out-Null
  Start-Sleep 3
  Check 'the setting does not turn on what the switch turned off' ((& $state) -eq 'Stopped')
  Ztnet up | Out-Null
  Wait-For 'the switch connects at home with the setting off' { (& $state) -eq 'Running' }
  Ztnet trusted on | Out-Null
  Ztnet trusted remove Home | Out-Null
  Ztnet trusted add Home --any-ssid --check 127.0.0.1:8443 | Out-Null
  Ztnet trusted list | Write-Host
  Wait-For 'it pauses again' { (& $state) -eq 'Stopped' }
  # The service notices by itself that the network is another one: another router answers.
  Stop-Process -Id $page.Id -Force
  New-NetIPAddress -InterfaceAlias 'Loopback Pseudo-Interface 1' -IPAddress 192.0.2.10 `
    -PrefixLength 32 -PolicyStore ActiveStore | Out-Null
  Wait-For 'it resumes by itself on another network' { (& $state) -eq 'Running' }
  $page = Start-Process openssl $serve -PassThru -WindowStyle Hidden
  $started += $page
  Start-Sleep 2
  Remove-NetIPAddress -IPAddress 192.0.2.10 -PolicyStore ActiveStore -Confirm:$false
  Wait-For 'it pauses by itself back at home' { (& $state) -eq 'Stopped' }
  Ztnet trusted remove Home | Out-Null
  Wait-For 'it resumes when the network is no longer trusted' { (& $state) -eq 'Running' }

  $backup = Join-Path $work 'backup.json'
  Ztnet backup $backup | Out-Null
  Rule reset $blocked
  Check 'a reset app is open' (Reaches $blocked 'https://example.com')
  $out = Ztnet restore --yes $backup
  if ($out -match 'confirm') { Ztnet firewall confirm | Out-Null }
  Check 'a restored rule blocks again' (-not (Reaches $blocked 'https://example.com'))

  if ($Screens) {
    New-Item -ItemType Directory -Force $Screens | Out-Null
    # A browser that another installer opened would cover the window.
    Get-CimInstance Win32_Process -Filter "Name='msedge.exe'" |
      Where-Object CommandLine -NotMatch '--type=' | ForEach-Object { Write-Host "open: $($_.CommandLine)" }
    Stop-Process -Name msedge -Force -ErrorAction Ignore
    $window = Start-Process "$env:ProgramFiles\ZTNET\ztnet-desktop.exe" -PassThru
    $started += $window
    Start-Sleep 12
    Check 'the desktop app keeps running' (-not $window.HasExited)
    $window.Refresh()
    Write-Host "window: $($window.MainWindowTitle)"
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $size = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = [Drawing.Bitmap]::new($size.Width, $size.Height)
    try {
      [Drawing.Graphics]::FromImage($picture).CopyFromScreen(0, 0, 0, 0, $picture.Size)
      $picture.Save((Join-Path $Screens 'desktop.png'))
    } catch { Write-Host "no screenshot: $_" }
    Stop-Process -Id $window.Id -Force
    Start-Sleep 1
  }

  Ask @{ op = 'sign_out' } | Out-Null
  Wait-For 'the device signs out' { (& $state) -eq 'NeedsLogin' }

  # An update, with the default of the setup's page. The page itself takes clicks, so the old
  # uninstaller is started here the way the page starts it, by a setup of another version.
  $folder = "$env:ProgramFiles\ZTNET"
  Check 'the app is blocked before an update' (-not (Reaches $blocked 'https://example.com'))
  $env:ZTNET_SETUP = '9.9.9'
  $old = Start-Process "$folder\uninstall.exe" "/S _?=$folder" -Wait -PassThru
  Remove-Item Env:ZTNET_SETUP
  Check 'the old uninstaller reports success' ($old.ExitCode -eq 0)
  Check 'and removes the desktop app' (-not (Test-Path "$folder\ztnet-desktop.exe"))
  Check 'but not the program that removes the filters' (Test-Path $ztnet)
  Check 'the block holds after a cancel' (-not (Reaches $blocked 'https://example.com'))
  Start-Process $Setup '/S' -Wait
  Check 'the block holds after the update' (-not (Reaches $blocked 'https://example.com'))
  Check 'and the service runs again' ((Get-Service ZTNET).Status -eq 'Running')

  Start-Process "$folder\uninstall.exe" '/S' -Wait
  Wait-For 'the uninstaller removes the service' { -not (Get-Service ZTNET -ErrorAction Ignore) }
  Check 'and every filter' ((Filters) -eq 0)
  Check 'so the app is open again' (Reaches $blocked 'https://example.com')
} finally {
  foreach ($process in $started) { Stop-Process -Id $process.Id -Force -ErrorAction Ignore }
  foreach ($log in "$data\service.log", "$work\headscale.log") {
    if (Test-Path $log) { Get-Content $log -Tail 60 | Write-Host }
  }
}
if ($failed) { throw "$($failed.Count) checks failed: $($failed -join '; ')" }
Write-Host 'All checks passed.'
