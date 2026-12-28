# shellcheck shell=bash

: "${definitionsPath:?source from devbox/test.sh after the provision definitions are written}"

: > "$commandLog"
printf '0.31.0\n' > "$stubState/glimmervoid-version"
newerVersionOutput="$(runProvisionFunction installDevboxGlimmervoid)"
check "a newer in-app release satisfies the version floor" outputHas "$newerVersionOutput" '[present] glimmervoid: 0.31.0'
check "a newer in-app release is never downgraded" logLacks 'glimmervoid-installer'
rm -f "$stubState/listening-3456" "$stubState/listening-3457"
printf '0.28.0\n' > "$stubState/glimmervoid-version"
olderVersionOutput="$(runProvisionFunction installDevboxGlimmervoid)"
check "an older release upgrades to the minimum" outputHas "$olderVersionOutput" '[installed] glimmervoid: 0.29.1'
printf '0.29.1-rc.1\n' > "$stubState/glimmervoid-version"
prereleaseOutput="$(runProvisionFunction installDevboxGlimmervoid)"
check "a prerelease of the minimum upgrades to the minimum" outputHas "$prereleaseOutput" '[installed] glimmervoid: 0.29.1'

withdrawCommand node
rm -f "$coreBin/node" "$glimmervoidBinaryStubPath" "$stubState/glimmervoid-version"
: > "$commandLog"
nodelessPrepareStatus=0
nodelessPrepareOutput="$(runRemoteProvision prepare 2>&1)" || nodelessPrepareStatus=$?
nodelessProvisionStatus=0
nodelessProvisionOutput="$(runRemoteProvision provision 2>&1)" || nodelessProvisionStatus=$?
nodelessRestartOutput="$(runRemoteProvision restart 2>&1)" || true
linkCoreUtilities node
provideCommand node
check "a box without node yet prepares" test "$nodelessPrepareStatus" -eq 0
check "prepare installs no NodeSource node" logLacks 'nodesource'
check "prepare installs glimmervoid without node" outputHas "$nodelessPrepareOutput" '[installed] glimmervoid: 0.29.1'
check "provision on a box whose converge has not installed node yet stops" test "$nodelessProvisionStatus" -ne 0
check "provision without node says the dotfiles converge installs it" \
  outputHas "$nodelessProvisionOutput" '[warned] node: missing until the dotfiles converge installs it through mise; nothing changed'
check "restart without node names node instead of an unmergeable config" \
  outputHas "$nodelessRestartOutput" '[warned] node: missing until the dotfiles converge installs it through mise; nothing changed'
