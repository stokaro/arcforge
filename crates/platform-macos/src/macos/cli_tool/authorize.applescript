-- Only the system location uses the macOS authorization dialog. The
-- bundle path is a quoted argument, never part of the shell program.
on run argv
    set programText to item 1 of argv
    set operation to item 2 of argv
    set toolPath to item 3 of argv
    set expectedID to item 4 of argv
    set commandText to "/bin/sh -c " & quoted form of programText & " arcforge-cli " & quoted form of operation & " /usr/local/bin " & quoted form of toolPath & " " & quoted form of expectedID
    try
        return do shell script commandText with administrator privileges
    on error number -128
        return "canceled"
    end try
end run
