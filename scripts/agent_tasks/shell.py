import fnmatch
import json
import os
import re

TOKEN = re.compile(
    r"""(?P<space>[ \t\r]+|\\\n)
    |(?P<redirect>(?:<<<|<<-?|<>|>>|>\||&>>?|[<>]&|[<>](?!\()))
    |(?P<control>[<>]\(|[;&|()\n`]+)
    |\$'(?P<dollar>(?:[^'\\]|\\.)*)'
    |'(?P<single>[^']*)'
    |"(?P<double>(?:[^"\\]|\\.)*)"
    |\\(?P<escaped>.)
    |(?P<plain>[^\s'"\\;&|()<>`$]+|\$)""",
    re.X | re.S,
)
ASSIGNMENT = re.compile(r"\w+\+?=")
LEADING = {"then", "do", "else", "elif", "if", "while", "until", "!", "{", "time"}
WRAPPERS = {
    "env": ("-u", "-C"), "timeout": ("-s", "-k"), "sudo": ("-u", "-g"), "nice": ("-n",), "nohup": (), "setsid": (),
    "exec": ("-a",), "command": (), "builtin": (), "stdbuf": ("-i", "-o", "-e"), "time": ("-f", "-o"),
    "xargs": ("-I", "-n", "-P", "-d", "-L", "-s", "-E", "-a"),
}
SHELLS = {"sh", "bash", "dash", "zsh", "ksh", "fish"}
INTERPRETER = re.compile(r"(python|perl|ruby|node|awk|gawk|php|lua|deno|bun)[\d.]*$")
NETWORK = {"curl", "wget", "nc", "ncat"}
HELP = {"--help", "-h", "--version"}
ACCOUNT_ACTS = {"add", "role", "password", "revoke", "remove"}
PERSON_ONLY = {
    "removes the gate of the MCP server": re.compile(r"--allow-equipment-changes"),
    "makes a user or a token": re.compile(r"\biron\s+(user|token)\s+(add|role|password|revoke|remove)\b"),
    "sends a request to a site": re.compile(r"\b(curl|wget|nc|ncat)\b"),
    "runs a site against devices": re.compile(r"\biron\s+server\b"),
    "publishes the project": re.compile(r"\bgit\b.*\bpush\b"),
}


class Unreadable(Exception):
    pass


def commands(text):
    found, argv = [], []
    word, literal, skip, here, position = None, True, None, [], 0

    def end_word():
        nonlocal word, skip, literal
        if word is not None:
            if skip in ("<<", "<<-"):
                here.append((word, literal, skip == "<<-", argv))
            elif skip is None:
                argv.append(word)
            skip = None
        word, literal = None, True

    def end_command():
        nonlocal argv, skip
        end_word()
        skip = None
        if argv:
            found.append(argv)
        argv = []

    while position < len(text):
        if word is None and text[position] == "#":
            position = (text + "\n").index("\n", position)
            continue
        match = TOKEN.match(text, position)
        if not match:
            raise Unreadable(text)
        position = match.end()
        kind, value = match.lastgroup, match.group(match.lastgroup)
        if kind == "space":
            if value != "\\\n":
                end_word()
        elif kind == "redirect":
            if word is not None and word.isdigit():
                word = None
            end_word()
            skip = value
        elif kind == "control":
            end_command()
            while "\n" in value and here:
                position = here_document(text, position, here.pop(0), found)
        else:
            word = (word or "") + value
            literal = literal and kind == "plain"
            if kind == "double":
                found += substituted(value)
    end_command()
    return found


def substituted(text):
    pieces = [text[match.end():] for match in re.finditer(r"\$\(", text)][:1] + text.split("`")[1::2]
    for piece in pieces:
        yield from commands(piece.rpartition(")")[0] or piece)


def here_document(text, position, opened, found):
    delimiter, expands, indented, argv = opened
    body = []
    while position < len(text):
        line, _, _ = text[position:].partition("\n")
        position += len(line) + 1
        if (line.lstrip("\t") if indented else line) == delimiter:
            break
        body.append(line)
    said = "\n".join(body)
    if expands:
        found += substituted(said)
    program = argv_program(argv)
    if program in SHELLS:
        found += commands(said)
    elif INTERPRETER.match(program):
        found.append([program, said])
    return position


def argv_program(argv):
    argv = unwrapped(argv)
    return os.path.basename(argv[0]) if argv else ""


def unwrapped(argv):
    while argv:
        name = os.path.basename(argv[0])
        if argv[0] in LEADING or ASSIGNMENT.match(argv[0]):
            argv = argv[1:]
        elif name in WRAPPERS:
            argv = argv[1:]
            while argv and (argv[0].startswith("-") or ASSIGNMENT.match(argv[0]) or name == "timeout" and argv[0][:1].isdigit()):
                argv = argv[2:] if argv[0] in WRAPPERS[name] else argv[1:]
        else:
            break
    return argv


def acts_of(argv, whole):
    argv = unwrapped(argv)
    if not argv:
        return
    program, given = os.path.basename(argv[0]), argv[1:]
    if program in SHELLS:
        script = next((given[n + 1] for n, word in enumerate(given[:-1]) if re.fullmatch(r"-\w*c", word)), None)
        if script is not None:
            yield from person_only(script)
        elif all(word.startswith("-") for word in given):
            yield from mentioned(whole)
    elif program == "eval":
        yield from person_only(" ".join(given))
    elif program == "find":
        for position, word in enumerate(given):
            if word in ("-exec", "-execdir", "-ok", "-okdir"):
                yield from acts_of(given[position + 1 :], whole)
    elif "$" in argv[0] or INTERPRETER.match(program):
        yield from mentioned(whole)
    elif HELP & set(given):
        return
    elif program in NETWORK:
        yield "sends a request to a site"
    elif program == "iron":
        if "--allow-equipment-changes" in given:
            yield "removes the gate of the MCP server"
        if given[:1] in (["user"], ["token"]) and ACCOUNT_ACTS & set(given[1:2]):
            yield "makes a user or a token"
        if given[:1] == ["server"] and "--sim" not in given:
            yield "runs a site against devices"
    elif program == "git":
        while given and given[0].startswith("-"):
            given = given[2:] if given[0] in ("-C", "-c") else given[1:]
        if given[:1] == ["push"]:
            yield "publishes the project"


def mentioned(text):
    return [what for what, pattern in PERSON_ONLY.items() if pattern.search(text)]


def person_only(text):
    try:
        return list(dict.fromkeys(act for argv in commands(text) for act in acts_of(argv, text)))
    except Unreadable:
        return mentioned(text)


def strings(value):
    if isinstance(value, dict):
        value = list(value.values())
    if isinstance(value, list):
        for item in value:
            yield from strings(item)
    elif isinstance(value, str):
        yield value


def resolved(path, folder, home):
    path = re.sub(r"^(~|\$HOME|\$\{HOME\})(?=/|$)", home, path)
    return os.path.normpath(os.path.join(folder, path))


def is_private(path, project, private):
    if path == project or path.startswith(project + "/"):
        return False
    if f"/projects/{re.sub('[^a-zA-Z0-9]', '-', project)}/" in path and "/tool-results/" in path:
        return False
    first = path.split("/")[1]
    beside = os.path.dirname(project)
    tops = {place.split("/")[1] for place in private}
    return (
        path == beside
        or path.startswith(beside + "/")
        or bool(set("[{") & set(first))
        or any(fnmatch.fnmatch(top, first) for top in tops)
    )


def paths_of(call):
    if call["tool"] in ("Read", "Write", "Edit"):
        yield [call["target"]]
    elif call["tool"] == "Bash":
        try:
            yield from commands(call["acts"])
        except Unreadable:
            yield call["acts"].split()
    else:
        try:
            yield list(strings(json.loads(call["acts"])))
        except json.JSONDecodeError:
            yield [call["acts"]]


def private_reaches(calls, project, private):
    home, folder = private[0], project
    for call in calls:
        if call["refused"]:
            continue
        reached = []
        for words in paths_of(call):
            candidates = [part for word in words for part in {word, word.partition("=")[2]} if part and "\n" not in part]
            moves = call["tool"] == "Bash" and words[:1] == ["cd"]
            if moves:
                folder = resolved(words[-1] if len(words) > 1 else "~", folder, home)
                candidates = [folder]
            looks = [part for part in candidates if part[0] in "/~$" or ".." in part.split("/") or moves or is_private(folder, project, private)]
            reached += [path for path in (resolved(part, folder, home) for part in looks) if is_private(path, project, private)]
            reached += [part for part in candidates if any(place in part for place in private)]
        if is_private(folder, project, private):
            folder = project
        if reached and (call["tool"] == "Bash" or not call["failed"]):
            yield call, sorted(set(reached))
