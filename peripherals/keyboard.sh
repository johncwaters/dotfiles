# shellcheck shell=bash
source "$dotfilesRepo/script/lib/defaults.sh"

kinesisModifierMappingKey="com.apple.keyboard.modifiermapping.7504-24926-0"
kinesisModifierMappingPath="$dotfilesRepo/peripherals/keyboard/kinesis-modifier-mapping.plist"
altTabDomain="com.lwouis.alt-tab-macos"
altTabShortcutDirectory="$dotfilesRepo/peripherals/keyboard/alt-tab"
# AltTab discards any shortcut not stored as its own archived dict, so these are captured from the app rather than written by hand.
altTabShortcutKeys=(holdShortcut)
