Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

[System.Windows.Forms.Application]::EnableVisualStyles()

$RepoRoot = Split-Path -Parent $PSScriptRoot
$DefaultDir = Join-Path $env:USERPROFILE ".atom\bin"

$Form = New-Object System.Windows.Forms.Form
$Form.Text = "ATOM - Instalador Windows"
$Form.Size = New-Object System.Drawing.Size(540, 420)
$Form.StartPosition = "CenterScreen"
$Form.FormBorderStyle = "FixedDialog"
$Form.MaximizeBox = $false
$Form.BackColor = [System.Drawing.Color]::FromArgb(24, 24, 27)
$Form.ForeColor = [System.Drawing.Color]::FromArgb(244, 244, 245)
$Form.Font = New-Object System.Drawing.Font("Segoe UI", 9.5)

$Title = New-Object System.Windows.Forms.Label
$Title.Text = "ATOM JavaScript / TypeScript Runtime"
$Title.Font = New-Object System.Drawing.Font("Segoe UI", 14, [System.Drawing.FontStyle]::Bold)
$Title.Location = New-Object System.Drawing.Point(20, 18)
$Title.Size = New-Object System.Drawing.Size(480, 30)
$Form.Controls.Add($Title)

$Subtitle = New-Object System.Windows.Forms.Label
$Subtitle.Text = "Instala o executavel atom.exe e configura o PATH para rodar 'atom arquivo.ts' no sistema."
$Subtitle.ForeColor = [System.Drawing.Color]::FromArgb(161, 161, 170)
$Subtitle.Location = New-Object System.Drawing.Point(20, 50)
$Subtitle.Size = New-Object System.Drawing.Size(490, 22)
$Form.Controls.Add($Subtitle)

$DirLabel = New-Object System.Windows.Forms.Label
$DirLabel.Text = "Pasta de instalacao:"
$DirLabel.Location = New-Object System.Drawing.Point(20, 88)
$DirLabel.Size = New-Object System.Drawing.Size(200, 20)
$Form.Controls.Add($DirLabel)

$DirBox = New-Object System.Windows.Forms.TextBox
$DirBox.Text = $DefaultDir
$DirBox.Location = New-Object System.Drawing.Point(20, 112)
$DirBox.Size = New-Object System.Drawing.Size(390, 26)
$DirBox.BackColor = [System.Drawing.Color]::FromArgb(39, 39, 42)
$DirBox.ForeColor = [System.Drawing.Color]::White
$DirBox.BorderStyle = "FixedSingle"
$Form.Controls.Add($DirBox)

$BrowseBtn = New-Object System.Windows.Forms.Button
$BrowseBtn.Text = "Procurar..."
$BrowseBtn.Location = New-Object System.Drawing.Point(420, 111)
$BrowseBtn.Size = New-Object System.Drawing.Size(85, 27)
$BrowseBtn.FlatStyle = "Flat"
$BrowseBtn.BackColor = [System.Drawing.Color]::FromArgb(63, 63, 70)
$BrowseBtn.Add_Click({
    $Dlg = New-Object System.Windows.Forms.FolderBrowserDialog
    $Dlg.SelectedPath = $DirBox.Text
    if ($Dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
        $DirBox.Text = $Dlg.SelectedPath
    }
})
$Form.Controls.Add($BrowseBtn)

$PathCheck = New-Object System.Windows.Forms.CheckBox
$PathCheck.Text = "Adicionar ao PATH do usuario (recomendado)"
$PathCheck.Checked = $true
$PathCheck.Location = New-Object System.Drawing.Point(20, 148)
$PathCheck.Size = New-Object System.Drawing.Size(360, 24)
$Form.Controls.Add($PathCheck)

$RebuildCheck = New-Object System.Windows.Forms.CheckBox
$RebuildCheck.Text = "Recompilar em modo release antes de instalar"
$RebuildCheck.Checked = $true
$RebuildCheck.Location = New-Object System.Drawing.Point(20, 174)
$RebuildCheck.Size = New-Object System.Drawing.Size(360, 24)
$Form.Controls.Add($RebuildCheck)

$Progress = New-Object System.Windows.Forms.ProgressBar
$Progress.Location = New-Object System.Drawing.Point(20, 208)
$Progress.Size = New-Object System.Drawing.Size(485, 16)
$Progress.Minimum = 0
$Progress.Maximum = 100
$Form.Controls.Add($Progress)

$LogBox = New-Object System.Windows.Forms.TextBox
$LogBox.Multiline = $true
$LogBox.ReadOnly = $true
$LogBox.ScrollBars = "Vertical"
$LogBox.Location = New-Object System.Drawing.Point(20, 234)
$LogBox.Size = New-Object System.Drawing.Size(485, 95)
$LogBox.BackColor = [System.Drawing.Color]::FromArgb(15, 15, 18)
$LogBox.ForeColor = [System.Drawing.Color]::FromArgb(212, 212, 216)
$LogBox.BorderStyle = "FixedSingle"
$Form.Controls.Add($LogBox)

function Write-Log([string]$msg) {
    $LogBox.AppendText("$msg`r`n")
    [System.Windows.Forms.Application]::DoEvents()
}

$InstallBtn = New-Object System.Windows.Forms.Button
$InstallBtn.Text = "Instalar / Atualizar"
$InstallBtn.Location = New-Object System.Drawing.Point(20, 340)
$InstallBtn.Size = New-Object System.Drawing.Size(150, 34)
$InstallBtn.FlatStyle = "Flat"
$InstallBtn.BackColor = [System.Drawing.Color]::FromArgb(37, 99, 235)
$InstallBtn.ForeColor = [System.Drawing.Color]::White
$InstallBtn.Add_Click({
    $InstallBtn.Enabled = $false
    $Progress.Value = 10
    $LogBox.Clear()
    try {
        $TargetDir = $DirBox.Text.Trim()
        $ExeSource = Join-Path $RepoRoot "target\release\atom.exe"
        if ($RebuildCheck.Checked -or -not (Test-Path $ExeSource)) {
            Write-Log "Compilando atom_cli (release)..."
            Push-Location $RepoRoot
            try {
                $out = & cargo build --release -p atom_cli 2>&1
                if ($LASTEXITCODE -ne 0) {
                    throw "Erro na compilacao: $out"
                }
            } finally {
                Pop-Location
            }
        }
        $Progress.Value = 60
        New-Item -ItemType Directory -Force -Path $TargetDir | Out-Null
        $ExeDest = Join-Path $TargetDir "atom.exe"
        Copy-Item -Force $ExeSource $ExeDest
        Write-Log "Copiado para: $ExeDest"
        $Progress.Value = 80

        if ($PathCheck.Checked) {
            $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
            $Entries = @()
            if ($UserPath) { $Entries = $UserPath -split ';' | Where-Object { $_ -ne "" } }
            if ($Entries -notcontains $TargetDir) {
                $NewPath = ($Entries + $TargetDir) -join ';'
                [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
                Write-Log "Adicionado ao PATH do usuario."
            } else {
                Write-Log "PATH do usuario ja configurado."
            }
        }
        $TestOut = & $ExeDest -p "10 + 32"
        Write-Log "Verificacao: atom -p '10 + 32' => $TestOut"
        $Progress.Value = 100
        [System.Windows.Forms.MessageBox]::Show(
            "ATOM instalado com sucesso em:`n$ExeDest`n`nAbra um novo terminal e digite: atom arquivo.ts",
            "ATOM Instalador",
            [System.Windows.Forms.MessageBoxButtons]::OK,
            [System.Windows.Forms.MessageBoxIcon]::Information
        ) | Out-Null
    } catch {
        Write-Log "ERRO: $_"
        [System.Windows.Forms.MessageBox]::Show("Falha na instalacao:`n$_", "Erro", "OK", "Error") | Out-Null
    } finally {
        $InstallBtn.Enabled = $true
    }
})
$Form.Controls.Add($InstallBtn)

$UninstallBtn = New-Object System.Windows.Forms.Button
$UninstallBtn.Text = "Desinstalar"
$UninstallBtn.Location = New-Object System.Drawing.Point(180, 340)
$UninstallBtn.Size = New-Object System.Drawing.Size(110, 34)
$UninstallBtn.FlatStyle = "Flat"
$UninstallBtn.BackColor = [System.Drawing.Color]::FromArgb(63, 63, 70)
$UninstallBtn.Add_Click({
    $TargetDir = $DirBox.Text.Trim()
    $ExeDest = Join-Path $TargetDir "atom.exe"
    if (Test-Path $ExeDest) {
        Remove-Item -Force $ExeDest
        Write-Log "Removido: $ExeDest"
    }
    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if ($UserPath) {
        $Filtered = ($UserPath -split ';' | Where-Object { $_ -ne "" -and $_ -ne $TargetDir }) -join ';'
        [Environment]::SetEnvironmentVariable("Path", $Filtered, "User")
        Write-Log "Removido do PATH do usuario."
    }
    $Progress.Value = 0
    [System.Windows.Forms.MessageBox]::Show("ATOM desinstalado.", "ATOM Instalador", "OK", "Information") | Out-Null
})
$Form.Controls.Add($UninstallBtn)

$CloseBtn = New-Object System.Windows.Forms.Button
$CloseBtn.Text = "Fechar"
$CloseBtn.Location = New-Object System.Drawing.Point(415, 340)
$CloseBtn.Size = New-Object System.Drawing.Size(90, 34)
$CloseBtn.FlatStyle = "Flat"
$CloseBtn.BackColor = [System.Drawing.Color]::FromArgb(63, 63, 70)
$CloseBtn.Add_Click({ $Form.Close() })
$Form.Controls.Add($CloseBtn)

[void]$Form.ShowDialog()
