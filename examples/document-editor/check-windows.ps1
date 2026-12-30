# Run with PowerShell 7.3+ on a Windows desktop. Inspect only the temporary
# editor instance below through the OS provider, without global keystrokes.
[CmdletBinding(DefaultParameterSetName = 'Preview')]
param(
    [Parameter(Mandatory)]
    [string] $Executable,
    [ValidateSet('en-US', 'zh-CN')]
    [string] $Locale = 'en-US',
    [Parameter(ParameterSetName = 'Preview')]
    [switch] $TextDemo,
    [Parameter(ParameterSetName = 'RichEditor')]
    [switch] $RichEditor,
    [Parameter(ParameterSetName = 'RichDemo')]
    [switch] $RichDemo
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

if (-not ('DraftWindowProbe' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class DraftWindowProbe {
    private delegate bool Enumerate(IntPtr window, IntPtr data);
    [DllImport("user32.dll")]
    private static extern bool EnumWindows(Enumerate callback, IntPtr data);
    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    public static IntPtr[] Windows(uint expectedPid) {
        var matches = new List<IntPtr>();
        EnumWindows((window, data) => {
            GetWindowThreadProcessId(window, out uint pid);
            if (pid == expectedPid) {
                var name = new StringBuilder(256);
                GetWindowText(window, name, name.Capacity);
                if (name.ToString().Contains("Draft")) matches.Add(window);
            }
            return true;
        }, IntPtr.Zero);
        return matches.ToArray();
    }
}
'@
}

function Get-DraftRange($Range, [int]$Offset, [int]$Length) {
    $start = [System.Windows.Automation.Text.TextPatternRangeEndpoint]::Start
    $end = [System.Windows.Automation.Text.TextPatternRangeEndpoint]::End
    $character = [System.Windows.Automation.Text.TextUnit]::Character
    $part = $Range.Clone()
    $part.MoveEndpointByRange($end, $Range, $start)
    $null = $part.MoveEndpointByUnit($end, $character, $Offset + $Length)
    $null = $part.MoveEndpointByUnit($start, $character, $Offset)
    return $part
}

function Get-DraftLinkedDocument($Root) {
    # Undo starts a fresh document revision. Never use the previous UIA
    # provider to decide whether formatting survived the new revision.
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        [System.Windows.Automation.ControlType]::Edit)
    $editors = $Root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)
    foreach ($item in $editors) {
        $pattern = $null
        if ($item.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pattern)) {
            $range = $pattern.DocumentRange
            if ($range -and $range.GetText(-1) -eq 'North and South') { return $range }
        }
    }
}

function Test-DraftRichEditor($Root, $Nodes, $Language) {
    $boldName, $undoName = if ($Language -eq 'zh-CN') { '粗体', '撤销' } else { 'Bold', 'Undo' }
    $buttons = @{}
    $editor = $null
    $link = $null
    foreach ($node in $Nodes) {
        $type = $node.Current.ControlType
        if ($type -eq [System.Windows.Automation.ControlType]::Button) {
            $buttons[$node.Current.Name] = $node
        } elseif ($type -eq [System.Windows.Automation.ControlType]::Hyperlink -and $node.Current.Name -eq 'North') {
            $link = $node
        } elseif ($type -eq [System.Windows.Automation.ControlType]::Edit) {
            $pattern = $null
            if ($node.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pattern) -and
                $pattern.DocumentRange.GetText(-1) -eq 'North and South') { $editor = $pattern }
        }
    }
    if (!$link -or !$editor -or !$buttons[$boldName] -or !$buttons[$undoName]) {
        throw "Missing linked editor or formatting commands in $Language"
    }
    $invoke = [System.Windows.Automation.InvokePattern]::Pattern
    $link.GetCurrentPattern($invoke).Invoke()
    $until = [DateTime]::UtcNow.AddSeconds(8)
    do {
        Start-Sleep -Milliseconds 100
        $items = $Root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        $destination = $items | Where-Object { $_.Current.Name -like '*#north*' } | Select-Object -First 1
    } while (!$destination -and [DateTime]::UtcNow -lt $until)
    if (!$destination) { throw 'Link invocation did not update the status message' }
    $editor.DocumentRange.Select()
    $until = [DateTime]::UtcNow.AddSeconds(8)
    do {
        Start-Sleep -Milliseconds 100
        $selection = $editor.GetSelection()
    } while ((!$selection -or $selection[0].GetText(-1) -ne 'North and South') -and [DateTime]::UtcNow -lt $until)
    if (!$selection -or $selection[0].GetText(-1) -ne 'North and South') { throw 'Mixed selection was lost' }
    $weight = [System.Windows.Automation.TextPattern]::FontWeightAttribute
    foreach ($name in $boldName, $undoName) {
        $buttons[$name].GetCurrentPattern($invoke).Invoke()
        $until = [DateTime]::UtcNow.AddSeconds(8)
        $verified = $false
        do {
            Start-Sleep -Milliseconds 100
            $current = Get-DraftLinkedDocument $Root
            if (!$current) { continue }
            $north = Get-DraftRange $current 0 5
            $south = Get-DraftRange $current 10 5
            $strong = $south.GetAttributeValue($weight) -eq 700
            $verified = $north.GetText(6) -eq 'North' -and $north.GetAttributeValue($weight) -eq 700 -and
                $south.GetText(6) -eq 'South' -and $strong -eq ($name -eq $boldName)
        } while (!$verified -and [DateTime]::UtcNow -lt $until)
        if (!$verified) { throw "Formatting failed for $name" }
    }
    Write-Output "Passed $Language UI Automation for an editable link, mixed selection, formatting and undo."
}

function Invoke-DraftTool($Root, [string]$Label) {
    $condition = [System.Windows.Automation.PropertyCondition]::new(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Label)
    $until = [DateTime]::UtcNow.AddSeconds(8)
    do {
        $items = $Root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)
        foreach ($item in $items) {
            $pattern = $null
            if ($item.Current.IsEnabled -and
                $item.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
                $pattern.Invoke()
                return
            }
        }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $until)
    throw "No enabled toolbar action $Label"
}

function Test-DraftNoteObjects($Root, $Editor, $Language, $Original, $Prefix, $Undo) {
    $picture, $lists, $tasks, $check, $clear = if ($Language -eq 'zh-CN') {
        '插入日出插图', '列表', '任务', '切换完成', '移除列表'
    } else {
        'Insert a sunrise illustration', 'Lists', 'Tasks', 'Toggle task', 'Remove list'
    }
    # The preceding sequence ended with an excerpt replacing the title.
    Invoke-DraftTool $Root $Undo
    $until = [DateTime]::UtcNow.AddSeconds(8)
    do {
        Start-Sleep -Milliseconds 80
        $range = $Editor.DocumentRange
    } while ($range.GetText(-1) -cne $Original -and [DateTime]::UtcNow -lt $until)
    # The previous test also turned off bold before inserting the excerpt.
    # Undo that edit separately so later tests start with the original marks.
    Invoke-DraftTool $Root $Undo
    $weight = [System.Windows.Automation.TextPattern]::FontWeightAttribute
    $until = [DateTime]::UtcNow.AddSeconds(8)
    do {
        Start-Sleep -Milliseconds 80
        $title = Get-DraftRange $Editor.DocumentRange 0 $Prefix.Length
    } while ($title.GetAttributeValue($weight) -ne 700 -and [DateTime]::UtcNow -lt $until)
    if ($title.GetAttributeValue($weight) -ne 700) { throw "Original title weight missing in $Language" }
    $title.Select()
    $base = $title.GetBoundingRectangles()[0]
    $objectText = ([char]0xfffc).ToString() + $Original.Substring($Prefix.Length)
    foreach ($name in @('32 px', $Undo, $picture, $Undo, $lists, $tasks, $check, $clear)) {
        Invoke-DraftTool $Root $name
        $until = [DateTime]::UtcNow.AddSeconds(8)
        do {
            Start-Sleep -Milliseconds 100
            $range = $Editor.DocumentRange
            $visible = $range.GetText(-1)
            $rect = (Get-DraftRange $range 0 1).GetBoundingRectangles()[0]
            if ($name -ceq $picture) {
                $verified = $visible -ceq $objectText -and $rect.Width -gt $base.Width * 0.65
            } else {
                $verified = $visible -ceq $Original
                if ($name -ceq '32 px') {
                    $verified = $verified -and $rect.Height -gt $base.Height
                } elseif ($name -ceq $tasks -or $name -ceq $check) {
                    $verified = $verified -and $rect.X -gt $base.X + 5
                } else {
                    $verified = $verified -and [Math]::Abs($rect.X - $base.X) -lt 2 -and
                        [Math]::Abs($rect.Height - $base.Height) -lt 2
                }
            }
        } while (!$verified -and [DateTime]::UtcNow -lt $until)
        if (!$verified) { throw "Note geometry failed after $name in $Language ($base to $rect)" }
    }
}

function Test-DraftNoteTable($Root, $Editor, $Language, $Original, $Undo) {
    $paragraphs, $table, $select, $insert, $row, $column, $remove = if ($Language -eq 'zh-CN') {
        '段落', '表格', '全选', '插入 2 × 2', '加行', '加列', '移除表格'
    } else {
        'Paragraphs', 'Table', 'Select all', 'Insert 2 × 2', '+ Row', '+ Column', 'Remove table'
    }
    Invoke-DraftTool $Root $paragraphs
    Invoke-DraftTool $Root $table
    Invoke-DraftTool $Root $select
    # An empty grid has one LF per cell plus the outer insertion point.
    # UI Automation can expose a Windows CRLF for each LF.
    $cells, $join, $split = if ($Language -eq 'zh-CN') {
        '单元格', '向右合并', '拆分'
    } else {
        'Cells', 'Merge right', 'Split'
    }
    $top, $middle, $bottom = if ($Language -eq 'zh-CN') {
        '顶端对齐', '垂直居中', '底端对齐'
    } else {
        'Top', 'Middle', 'Bottom'
    }
    # Each alignment edit changes the accessible name without changing the text.
    # Undo each edit and the inner grid before merging the outer cells.
    $actions = @(
        $insert, $insert, $cells, $top, $middle, $bottom, $Undo, $Undo, $Undo, $Undo,
        $join, $split, $Undo, $Undo, $table, $row, $column, $remove, $Undo, $Undo, $Undo, $Undo
    )
    $expected = @(5, 10, 10, 10, 10, 10, 10, 10, 10, 5, 4, 5, 4, 5, 5, 7, 10, 0, 10, 7, 5, -1)
    for ($index = 0; $index -lt $actions.Count; $index++) {
        Invoke-DraftTool $Root $actions[$index]
        $until = [DateTime]::UtcNow.AddSeconds(8)
        do {
            Start-Sleep -Milliseconds 80
            $text = $Editor.DocumentRange.GetText(-1)
            if ($expected[$index] -lt 0) {
                $verified = $text -ceq $Original
            } else {
                $verified = ($text -replace '\r\n?|\u2029', "`n") -ceq ("`n" * $expected[$index])
            }
        } while (!$verified -and [DateTime]::UtcNow -lt $until)
        if (!$verified) {
            throw "Unexpected cell count after $($actions[$index]) in $Language (step $index, $($text.Length) characters)"
        }
    }
}

function Test-DraftTypography($Root, $Editor, $Language, $Original, $Undo) {
    $done, $layout, $quote, $type, $weight = if ($Language -eq 'zh-CN') {
        '完成', '排版', '引用', '高级字体', '半粗体'
    } else {
        'Done', 'Layout', 'Quote', 'Typography', 'Semibold'
    }
    Invoke-DraftTool $Root $done
    $range = Get-DraftRange $Editor.DocumentRange 0 2
    $base = $range.GetBoundingRectangles()[0]
    $range.Select()
    $attribute = [System.Windows.Automation.TextPattern]::FontWeightAttribute
    Invoke-DraftTool $Root $layout
    foreach ($action in @($quote, $Undo, $type, $weight, $Undo)) {
        Invoke-DraftTool $Root $action
        $until = [DateTime]::UtcNow.AddSeconds(8)
        do {
            Start-Sleep -Milliseconds 100
            $range = Get-DraftRange $Editor.DocumentRange 0 2
            $position = $range.GetBoundingRectangles()[0]
            $verified = $Editor.DocumentRange.GetText(-1) -ceq $Original
            if ($action -ceq $quote) {
                $verified = $verified -and $position.X -gt $base.X + 5
            } else {
                $expectedWeight = if ($action -ceq $weight) { 600 } else { 700 }
                $verified = $verified -and [Math]::Abs($position.X - $base.X) -lt 2 -and
                    $range.GetAttributeValue($attribute) -eq $expectedWeight
            }
        } while (!$verified -and [DateTime]::UtcNow -lt $until)
        if (!$verified) { throw "Unexpected accessible range after $action in $Language" }
    }
}

function Test-DraftRichNotes($Root, $Nodes, $Language) {
    $bold, $insert, $undo, $redo, $prefix, $quote = if ($Language -eq 'zh-CN') {
        '粗体', '插入摘录', '撤销', '重做', '沿着', '观察记录'
    } else {
        'Bold', 'Insert excerpt', 'Undo', 'Redo', 'Fi', 'Field note'
    }
    $buttons = @{}
    $editor = $null
    foreach ($node in $Nodes) {
        if ($node.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button) {
            $buttons[$node.Current.Name] = $node
        } elseif ($node.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit) {
            $node.SetFocus()
            $editor = $node.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
        }
    }
    if (!$editor -or !$buttons[$bold] -or !$buttons[$insert] -or !$buttons[$undo] -or !$buttons[$redo]) {
        throw "Missing rich note editor or toolbar in $Language"
    }
    $weight = [System.Windows.Automation.TextPattern]::FontWeightAttribute
    $original = $editor.DocumentRange.GetText(-1)
    $selection = Get-DraftRange $editor.DocumentRange 0 $prefix.Length
    if ($selection.GetText(-1) -cne $prefix -or $selection.GetAttributeValue($weight) -ne 700) {
        throw "Missing formatted title in $Language"
    }
    $selection.Select()
    $until = [DateTime]::UtcNow.AddSeconds(8)
    do {
        Start-Sleep -Milliseconds 100
        $ranges = $editor.GetSelection()
    } while ((!$ranges -or $ranges[0].GetText(-1) -cne $prefix) -and [DateTime]::UtcNow -lt $until)
    if (!$ranges -or $ranges[0].GetText(-1) -cne $prefix) { throw 'Cannot select the note title' }

    # One history contains the formatting-only edit and the styled insertion.
    $steps = @($bold, $insert, $undo, $undo, $redo, $redo)
    for ($index = 0; $index -lt $steps.Count; $index++) {
        # Reacquire the current provider after each selection or history
        # change. A disabled toolbar entry has no Invoke pattern.
        Invoke-DraftTool $Root $steps[$index]
        $until = [DateTime]::UtcNow.AddSeconds(8)
        do {
            Start-Sleep -Milliseconds 100
            $range = $editor.DocumentRange
            $text = $range.GetText(-1)
            $first = Get-DraftRange $range 0 $prefix.Length
            $strong = $first.GetAttributeValue($weight) -eq 700
            if ($index -in 1, 5) {
                $verified = $text.StartsWith($quote) -and $text.EndsWith($original.Substring($prefix.Length)) -and $strong
            } else {
                $ranges = $editor.GetSelection()
                $verified = $text -ceq $original -and $strong -eq ($index -eq 3) -and
                    $ranges -and $ranges[0].GetText(-1) -ceq $prefix
            }
        } while (!$verified -and [DateTime]::UtcNow -lt $until)
        if (!$verified) { throw "Rich note step $index failed for $($steps[$index]) in $Language" }
    }
    Test-DraftNoteObjects $Root $editor $Language $original $prefix $undo
    Test-DraftNoteTable $Root $editor $Language $original $undo
    Test-DraftTypography $Root $editor $Language $original $undo
    Write-Output "Passed $Language UI Automation for selection, fonts, lists, pictures, nested tables, cell alignment, merged cells, quote geometry, undo and redo."
}

function Test-DraftPreview($Root, $Nodes, $Language) {
    $caption, $preview, $link, $updatedLink = if ($Language -eq 'zh-CN') {
        '原文', '预览', '路线图', '查看小桥的位置'
    } else {
        'Source', 'Preview', 'trail map', 'Find the footbridge'
    }
    $edit = [System.Windows.Automation.ControlType]::Edit
    $hyperlink = [System.Windows.Automation.ControlType]::Hyperlink
    $fields = @{}
    $html = $null
    $found = $false
    foreach ($node in $Nodes) {
        $name = $node.Current.Name
        $type = $node.Current.ControlType
        if ($type -eq $edit) {
            $range = $node.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern).DocumentRange
            $fields[$name] = $range.GetText(-1)
        } elseif ($type -eq $hyperlink -and $name -eq $link) {
            $found = $true
        } elseif ($type -eq [System.Windows.Automation.ControlType]::Button -and $name -eq 'HTML') {
            $html = $node
        }
    }
    if (!$found -or !$html -or !$fields[$caption] -or !$fields[$preview] -or
        !$fields[$caption].Contains('(#map)') -or $fields[$preview].Contains('(#map)')) {
        throw "Missing visible label, source text, formatted preview or link in $Language"
    }
    $html.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    $until = [DateTime]::UtcNow.AddSeconds(10)
    do {
        Start-Sleep -Milliseconds 100
        $fresh = $Root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        $links = @($fresh | Where-Object { $_.Current.ControlType -eq $hyperlink } | ForEach-Object { $_.Current.Name })
        if ($links -contains $updatedLink -and $links -notcontains $link) {
            Write-Output "Passed $Language UI Automation for label association, source, preview and HTML switch."
            return
        }
    } while ([DateTime]::UtcNow -lt $until)
    throw "Link projection did not update after invoking HTML for $Language"
}

$exe = (Resolve-Path -LiteralPath $Executable).Path
$folder = [System.IO.Directory]::CreateTempSubdirectory('xrack-uia-')
$picture = Join-Path $folder.FullName 'mountains.png'
$document = Join-Path $folder.FullName 'sample.md'
$instance = $null
try {
    if ($TextDemo) {
        $arguments = @('--locale', $Locale, '--text-demo')
    } elseif ($RichDemo) {
        $arguments = @('--locale', $Locale, '--rich-demo')
    } elseif ($RichEditor) {
        [System.IO.File]::WriteAllText($document, '[**North**](#north) and South')
        $arguments = @('--locale', $Locale, ('"' + $document + '"'))
    } else {
        Copy-Item -LiteralPath "$PSScriptRoot/../media/assets/landscape.png" -Destination $picture
        $alt = 'Morning mountains · 清晨'
        $source = "**06:20** *wind* 中文 👩‍💻 العربية" + [Environment]::NewLine +
            [Environment]::NewLine + "![$alt](mountains.png)"
        [System.IO.File]::WriteAllText($document, $source)
        $meterName = if ($Locale -eq 'zh-CN') { '显示字符数' } else { 'Show character count' }
        $arguments = @('--locale', $Locale, ('"' + $document + '"'))
    }
    $instance = Start-Process -FilePath $exe -ArgumentList $arguments -WindowStyle Hidden -PassThru -WorkingDirectory $folder.FullName
    $until = [DateTime]::UtcNow.AddSeconds(35)
    $nodes = $null
    do {
        if ($instance.HasExited) { throw "Editor exited early with status $($instance.ExitCode)" }
        $windows = [DraftWindowProbe]::Windows($instance.Id)
        if ($windows.Length -gt 0) {
            $root = [System.Windows.Automation.AutomationElement]::FromHandle($windows[0])
            $nodes = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
            if ($nodes.Count -gt 6) { break }
        }
        Start-Sleep -Milliseconds 120
    } while ([DateTime]::UtcNow -lt $until)
    if ($nodes.Count -le 6) { throw 'No populated Windows UI Automation tree' }
    if ($TextDemo) {
        Test-DraftPreview $root $nodes $Locale
        return
    }
    if ($RichEditor) {
        Test-DraftRichEditor $root $nodes $Locale
        return
    }
    if ($RichDemo) {
        Test-DraftRichNotes $root $nodes $Locale
        return
    }

    $imageFound = $false
    $richEditable = $false
    $richReadOnly = $false
    $meter = $null
    foreach ($item in $nodes) {
        $attributes = $item.Current
        if ($attributes.ControlType -eq [System.Windows.Automation.ControlType]::Image -and $attributes.Name -eq $alt) {
            $imageFound = $true
        }
        $toggle = $null
        if ($attributes.Name -eq $meterName -and $item.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)) {
            $meter = $toggle
        }
        $pattern = $null
        if (-not $item.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pattern)) { continue }
        $range = $pattern.DocumentRange
        $value = $range.GetText(200)
        if (-not $value.StartsWith('06:20 wind')) { continue }
        if (-not $value.Contains('中文 👩‍💻 العربية')) { throw 'Mixed-script text was changed by the provider' }
        $strong = Get-DraftRange $range 0 5
        $italic = Get-DraftRange $range 6 4
        if ($strong.GetText(10) -ne '06:20' -or $strong.GetAttributeValue([System.Windows.Automation.TextPattern]::FontWeightAttribute) -ne 700) {
            throw 'The visible bold run is missing or has the wrong range'
        }
        if ($italic.GetText(10) -ne 'wind' -or $italic.GetAttributeValue([System.Windows.Automation.TextPattern]::IsItalicAttribute) -ne $true) {
            throw 'The visible italic run is missing or has the wrong range'
        }
        $unit = Get-DraftRange $range 7 1
        $unit.ExpandToEnclosingUnit([System.Windows.Automation.Text.TextUnit]::Format)
        if ($unit.GetText(200) -ne 'wind') {
            throw "Format navigation crossed an italic boundary. Actual text was '$($unit.GetText(200))'"
        }
        if ($range.GetAttributeValue([System.Windows.Automation.TextPattern]::IsReadOnlyAttribute) -eq $true) {
            $richReadOnly = $true
        } elseif ($attributes.IsKeyboardFocusable -and $attributes.Name) {
            $richEditable = $true
        }
    }
    if (-not ($imageFound -and $richEditable -and $richReadOnly)) {
        throw "Missing UI Automation data. Image $imageFound, editor $richEditable, preview $richReadOnly"
    }
    if ($null -eq $meter) { throw 'Missing character-count toggle' }
    $before = $meter.Current.ToggleState
    $meter.Toggle()
    $until = [DateTime]::UtcNow.AddSeconds(5)
    while ($meter.Current.ToggleState -eq $before -and [DateTime]::UtcNow -lt $until) {
        Start-Sleep -Milliseconds 80
    }
    if ($meter.Current.ToggleState -eq $before) { throw 'The counter did not respond to the Toggle action' }
    Write-Output "Passed $Locale UI Automation with $($nodes.Count) descendants, both rich text ranges, image description and counter action."
} finally {
    if ($null -ne $instance) {
        if (-not $instance.HasExited) {
            $null = $instance.CloseMainWindow()
            if (-not $instance.WaitForExit(5000)) {
                $instance.Kill()
                $instance.WaitForExit()
            }
        }
        $instance.Dispose()
    }
    foreach ($file in $picture, $document) {
        if (Test-Path -LiteralPath $file -PathType Leaf) { Remove-Item -LiteralPath $file }
    }
    $folder.Delete()
}
