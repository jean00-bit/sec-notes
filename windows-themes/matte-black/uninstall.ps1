# Remove o tema Matte Black. Depois escolha outro tema em
# Configurações > Personalização > Temas.

$ErrorActionPreference = 'SilentlyContinue'

Remove-Item "$env:LOCALAPPDATA\Microsoft\Windows\Themes\Matte Black.theme" -Force
Remove-Item "$env:LOCALAPPDATA\Microsoft\Windows Terminal\Fragments\MatteBlack" -Recurse -Force
Remove-Item "$env:LOCALAPPDATA\MatteBlackTheme" -Recurse -Force

# Devolve os settings.json do Terminal e do VS Code ao estado de antes
$backups = @(
    "$env:LOCALAPPDATA\Packages\Microsoft.WindowsTerminal_8wekyb3d8bbwe\LocalState\settings.json",
    "$env:LOCALAPPDATA\Packages\Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe\LocalState\settings.json",
    "$env:LOCALAPPDATA\Microsoft\Windows Terminal\settings.json",
    "$env:APPDATA\Code\User\settings.json"
)
foreach ($p in $backups) {
    if (Test-Path "$p.bak-matteblack") {
        Move-Item "$p.bak-matteblack" $p -Force
        Write-Host "Restaurado: $p"
    }
}

Write-Host 'Matte Black removido. Escolha outro tema em Configurações > Personalização > Temas.'
Start-Process 'ms-settings:themes'
