# Signed commits

Commits sign through Glimmervoid's Commit signing, which is on when `git config gpg.format` prints `ssh`. When it prints nothing, ask the carbon unit to switch on Commit signing in Glimmervoid and stop until they have. Then list the branch's unsigned commits, those `git log --format='%h %G?' <base>..HEAD` marks `N`; when any are listed, name them to the carbon unit and stop, since rewriting landed commits is their call. Commit signing is the one signing path, so leave key files unread and leave signing to it rather than a re-sign script.
