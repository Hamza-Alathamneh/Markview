"""Per-language fenced code block syntax highlighting for Markview.

Supports standard triple-backtick (```lang), tilde (~~~lang), and
double-backtick (``lang) code fences without misclassifying inline code spans.
"""
from dataclasses import dataclass
import re

FENCE_STATE_BASE = 256

SUBSTATE_NORMAL = 0
SUBSTATE_BLOCK_COMMENT = 1
SUBSTATE_PY_TRIPLE_DOUBLE = 2
SUBSTATE_PY_TRIPLE_SINGLE = 3

# Palette harmonized with Markview's dark (#1b2430) and light (#ffffff) themes.
# Each entry maps token kind -> (hex_color, bold, italic).
CODE_TOKEN_COLORS = {
    'dark': {
        'keyword': ('#c69ef5', True, False),
        'type': ('#7bd8c6', False, False),
        'builtin': ('#8ec5fc', False, False),
        'function': ('#7dd3fc', False, False),
        'string': ('#a6da95', False, False),
        'number': ('#f5a97f', False, False),
        'comment': ('#7f91a8', False, True),
        'preproc': ('#f28fad', True, False),
        'constant': ('#f5c28b', False, False),
        'variable': ('#f1d3a1', False, False),
        'fence': ('#8899ad', False, False),
        'fence_lang': ('#8edbcc', True, False),
        'plain': ('#e6be7a', False, False),
    },
    'light': {
        'keyword': ('#7c3aed', True, False),
        'type': ('#0f766e', False, False),
        'builtin': ('#1d4ed8', False, False),
        'function': ('#0369a1', False, False),
        'string': ('#15803d', False, False),
        'number': ('#c2410c', False, False),
        'comment': ('#64748b', False, True),
        'preproc': ('#be123c', True, False),
        'constant': ('#b45309', False, False),
        'variable': ('#92400e', False, False),
        'fence': ('#6b7789', False, False),
        'fence_lang': ('#176c60', True, False),
        'plain': ('#875206', False, False),
    },
}

_TRIPLE_FENCE_RE = re.compile(r'^(\s*)(`{3,}|~{3,})([ \t]*)(.*)$')
_DOUBLE_BACKTICK_FENCE_RE = re.compile(
    r'^(\s*)(``)([ \t]*)([A-Za-z0-9_+#.-]*(?:[ \t]+\{[^`\n]*\})?)[ \t]*$'
)
_FENCE_CLOSE_RE = re.compile(r'^(\s*)(`{2,}|~{3,})[ \t]*$')
_LANG_TOKEN_RE = re.compile(r'^([A-Za-z0-9_+#.-]+)')


@dataclass(frozen=True)
class LangSpec:
    name: str
    keywords: frozenset[str] = frozenset()
    types: frozenset[str] = frozenset()
    builtins: frozenset[str] = frozenset()
    constants: frozenset[str] = frozenset()
    line_comment: str = ''
    block_comment: bool = False
    triple_strings: bool = False
    backtick_strings: bool = False
    single_strings: bool = True
    c_preproc: bool = False
    decorators: bool = False
    dollar_vars: bool = False
    case_insensitive: bool = False
    mode: str = 'code'  # 'code' | 'html' | 'css' | 'json' | 'yaml' | 'toml'


LANG_SPECS: list[LangSpec] = [
    LangSpec('plain'),  # 0: unspecified language
    LangSpec(
        'python',
        keywords=frozenset({
            'and', 'as', 'assert', 'async', 'await', 'break', 'case', 'class',
            'continue', 'def', 'del', 'elif', 'else', 'except', 'finally',
            'for', 'from', 'global', 'if', 'import', 'in', 'is', 'lambda',
            'match', 'nonlocal', 'not', 'or', 'pass', 'raise', 'return',
            'try', 'while', 'with', 'yield',
        }),
        types=frozenset({
            'int', 'float', 'str', 'bool', 'bytes', 'bytearray', 'list',
            'tuple', 'dict', 'set', 'frozenset', 'object', 'type', 'complex',
            'Exception', 'ValueError', 'TypeError', 'KeyError', 'IndexError',
            'AttributeError', 'RuntimeError', 'OSError', 'FileNotFoundError',
        }),
        builtins=frozenset({
            'print', 'len', 'range', 'enumerate', 'zip', 'map', 'filter',
            'sum', 'min', 'max', 'abs', 'sorted', 'reversed', 'open', 'input',
            'isinstance', 'issubclass', 'hasattr', 'getattr', 'setattr',
            'super', 'id', 'repr', 'format', 'any', 'all', 'chr', 'ord',
            'hex', 'bin', 'oct', 'round', 'pow', 'dir', 'vars', 'callable',
            'iter', 'next', 'eval', 'exec', 'hash', 'help', 'slice', 'static',
        }),
        constants=frozenset({
            'True', 'False', 'None', 'self', 'cls', 'Ellipsis', 'NotImplemented',
        }),
        line_comment='#',
        triple_strings=True,
        decorators=True,
    ),  # 1
    LangSpec(
        'c',
        keywords=frozenset({
            'auto', 'break', 'case', 'const', 'continue', 'default', 'do',
            'else', 'enum', 'extern', 'for', 'goto', 'if', 'inline',
            'register', 'restrict', 'return', 'sizeof', 'static', 'struct',
            'switch', 'typedef', 'union', 'volatile', 'while', '_Alignas',
            '_Alignof', '_Atomic', '_Generic', '_Noreturn', '_Static_assert',
            '_Thread_local',
        }),
        types=frozenset({
            'void', 'char', 'short', 'int', 'long', 'float', 'double',
            'signed', 'unsigned', 'bool', '_Bool', 'size_t', 'ssize_t',
            'ptrdiff_t', 'intptr_t', 'uintptr_t', 'int8_t', 'int16_t',
            'int32_t', 'int64_t', 'uint8_t', 'uint16_t', 'uint32_t',
            'uint64_t', 'FILE', 'time_t', 'pid_t',
        }),
        builtins=frozenset({
            'printf', 'fprintf', 'sprintf', 'snprintf', 'scanf', 'sscanf',
            'fgets', 'fputs', 'puts', 'putchar', 'getchar', 'fopen', 'fclose',
            'fread', 'fwrite', 'malloc', 'calloc', 'realloc', 'free',
            'memcpy', 'memmove', 'memset', 'memcmp', 'strlen', 'strcpy',
            'strncpy', 'strcat', 'strcmp', 'strncmp', 'strchr', 'strstr',
            'atoi', 'strtol', 'exit', 'abort', 'assert', 'qsort', 'bsearch',
        }),
        constants=frozenset({
            'NULL', 'EOF', 'true', 'false', 'stdin', 'stdout', 'stderr',
            'EXIT_SUCCESS', 'EXIT_FAILURE', 'INT_MAX', 'INT_MIN',
        }),
        line_comment='//',
        block_comment=True,
        c_preproc=True,
    ),  # 2
    LangSpec(
        'cpp',
        keywords=frozenset({
            'alignas', 'alignof', 'and', 'asm', 'auto', 'break', 'case',
            'catch', 'class', 'concept', 'const', 'consteval', 'constexpr',
            'constinit', 'continue', 'co_await', 'co_return', 'co_yield',
            'decltype', 'default', 'delete', 'do', 'else', 'enum', 'explicit',
            'export', 'extern', 'final', 'for', 'friend', 'goto', 'if',
            'inline', 'mutable', 'namespace', 'new', 'noexcept', 'operator',
            'override', 'private', 'protected', 'public', 'register',
            'requires', 'return', 'sizeof', 'static', 'static_cast',
            'dynamic_cast', 'reinterpret_cast', 'const_cast', 'struct',
            'switch', 'template', 'this', 'throw', 'try', 'typedef', 'typeid',
            'typename', 'union', 'using', 'virtual', 'volatile', 'while',
        }),
        types=frozenset({
            'void', 'bool', 'char', 'wchar_t', 'char8_t', 'char16_t',
            'char32_t', 'short', 'int', 'long', 'float', 'double', 'signed',
            'unsigned', 'size_t', 'int8_t', 'int16_t', 'int32_t', 'int64_t',
            'uint8_t', 'uint16_t', 'uint32_t', 'uint64_t', 'string', 'wstring',
            'vector', 'map', 'unordered_map', 'set', 'unordered_set', 'array',
            'pair', 'tuple', 'optional', 'variant', 'unique_ptr', 'shared_ptr',
            'weak_ptr', 'span', 'ostream', 'istream', 'ifstream', 'ofstream',
            'stringstream', 'FILE',
        }),
        builtins=frozenset({
            'std', 'cout', 'cin', 'cerr', 'clog', 'endl', 'move', 'forward',
            'make_unique', 'make_shared', 'sort', 'find', 'printf', 'malloc',
            'free', 'memcpy', 'memset', 'strlen', 'assert', 'exit',
        }),
        constants=frozenset({'true', 'false', 'nullptr', 'NULL', 'EOF'}),
        line_comment='//',
        block_comment=True,
        c_preproc=True,
    ),  # 3
    LangSpec(
        'javascript',
        keywords=frozenset({
            'async', 'await', 'break', 'case', 'catch', 'class', 'const',
            'continue', 'debugger', 'default', 'delete', 'do', 'else',
            'export', 'extends', 'finally', 'for', 'from', 'function', 'if',
            'import', 'in', 'instanceof', 'let', 'new', 'of', 'return',
            'static', 'super', 'switch', 'this', 'throw', 'try', 'typeof',
            'var', 'void', 'while', 'with', 'yield',
        }),
        types=frozenset({
            'Array', 'Object', 'String', 'Number', 'Boolean', 'Map', 'Set',
            'Promise', 'Date', 'RegExp', 'Error', 'Symbol', 'BigInt', 'JSON',
            'Math', 'URL', 'HTMLElement',
        }),
        builtins=frozenset({
            'console', 'window', 'document', 'fetch', 'setTimeout',
            'setInterval', 'clearTimeout', 'clearInterval', 'parseInt',
            'parseFloat', 'isNaN', 'require', 'module', 'exports', 'process',
            'alert', 'confirm', 'prompt', 'localStorage', 'sessionStorage',
        }),
        constants=frozenset({'true', 'false', 'null', 'undefined', 'NaN', 'Infinity'}),
        line_comment='//',
        block_comment=True,
        backtick_strings=True,
    ),  # 4
    LangSpec(
        'typescript',
        keywords=frozenset({
            'abstract', 'as', 'async', 'await', 'break', 'case', 'catch',
            'class', 'const', 'continue', 'declare', 'default', 'delete', 'do',
            'else', 'enum', 'export', 'extends', 'finally', 'for', 'from',
            'function', 'if', 'implements', 'import', 'in', 'infer',
            'instanceof', 'interface', 'is', 'keyof', 'let', 'namespace',
            'new', 'of', 'override', 'private', 'protected', 'public',
            'readonly', 'return', 'satisfies', 'static', 'super', 'switch',
            'this', 'throw', 'try', 'type', 'typeof', 'var', 'void', 'while',
            'yield',
        }),
        types=frozenset({
            'any', 'unknown', 'never', 'string', 'number', 'boolean', 'object',
            'symbol', 'bigint', 'Array', 'Record', 'Partial', 'Required',
            'Readonly', 'Pick', 'Omit', 'Promise', 'Map', 'Set', 'Date',
        }),
        builtins=frozenset({
            'console', 'window', 'document', 'fetch', 'setTimeout',
            'setInterval', 'JSON', 'Math', 'parseInt', 'parseFloat',
        }),
        constants=frozenset({'true', 'false', 'null', 'undefined', 'NaN', 'Infinity'}),
        line_comment='//',
        block_comment=True,
        backtick_strings=True,
        decorators=True,
    ),  # 5
    LangSpec(
        'bash',
        keywords=frozenset({
            'if', 'then', 'elif', 'else', 'fi', 'for', 'in', 'do', 'done',
            'while', 'until', 'case', 'esac', 'function', 'select', 'time',
            'local', 'export', 'readonly', 'declare', 'typeset', 'unset',
            'return', 'exit', 'break', 'continue', 'shift', 'trap', 'source',
        }),
        builtins=frozenset({
            'echo', 'printf', 'read', 'cd', 'pwd', 'ls', 'cp', 'mv', 'rm',
            'mkdir', 'chmod', 'chown', 'cat', 'grep', 'sed', 'awk', 'find',
            'xargs', 'curl', 'wget', 'tar', 'git', 'sudo', 'test', 'set',
            'eval', 'exec', 'command', 'which', 'head', 'tail', 'sort', 'uniq',
        }),
        constants=frozenset({'true', 'false'}),
        line_comment='#',
        backtick_strings=True,
        dollar_vars=True,
    ),  # 6
    LangSpec(
        'powershell',
        keywords=frozenset({
            'begin', 'break', 'catch', 'class', 'continue', 'data', 'default',
            'do', 'dynamicparam', 'else', 'elseif', 'end', 'enum', 'exit',
            'filter', 'finally', 'for', 'foreach', 'from', 'function', 'if',
            'in', 'param', 'process', 'return', 'switch', 'throw', 'trap',
            'try', 'until', 'using', 'while',
        }),
        builtins=frozenset({
            'Write-Host', 'Write-Output', 'Write-Error', 'Get-Item',
            'Get-ChildItem', 'Set-Location', 'Copy-Item', 'Remove-Item',
            'New-Item', 'Test-Path', 'Join-Path', 'Resolve-Path',
            'Select-Object', 'Where-Object', 'ForEach-Object',
        }),
        constants=frozenset({'$true', '$false', '$null'}),
        line_comment='#',
        dollar_vars=True,
        case_insensitive=True,
    ),  # 7
    LangSpec(
        'sql',
        keywords=frozenset({
            'select', 'from', 'where', 'join', 'inner', 'left', 'right',
            'full', 'outer', 'cross', 'on', 'as', 'and', 'or', 'not', 'in',
            'is', 'like', 'ilike', 'between', 'exists', 'distinct', 'order',
            'by', 'asc', 'desc', 'group', 'having', 'limit', 'offset', 'union',
            'all', 'insert', 'into', 'values', 'update', 'set', 'delete',
            'create', 'alter', 'drop', 'table', 'index', 'view', 'database',
            'primary', 'foreign', 'key', 'references', 'unique', 'default',
            'check', 'constraint', 'case', 'when', 'then', 'else', 'end',
            'begin', 'commit', 'rollback', 'transaction', 'with',
        }),
        types=frozenset({
            'int', 'integer', 'bigint', 'smallint', 'tinyint', 'numeric',
            'decimal', 'float', 'double', 'real', 'char', 'varchar', 'text',
            'blob', 'boolean', 'bool', 'date', 'time', 'timestamp', 'json',
            'jsonb', 'uuid', 'serial',
        }),
        builtins=frozenset({
            'count', 'sum', 'avg', 'min', 'max', 'coalesce', 'nullif', 'cast',
            'lower', 'upper', 'length', 'substr', 'substring', 'trim', 'now',
        }),
        constants=frozenset({'null', 'true', 'false'}),
        line_comment='--',
        block_comment=True,
        case_insensitive=True,
    ),  # 8
    LangSpec(
        'java',
        keywords=frozenset({
            'abstract', 'assert', 'break', 'case', 'catch', 'class', 'const',
            'continue', 'default', 'do', 'else', 'enum', 'extends', 'final',
            'finally', 'for', 'if', 'implements', 'import', 'instanceof',
            'interface', 'native', 'new', 'package', 'private', 'protected',
            'public', 'record', 'return', 'sealed', 'static', 'strictfp',
            'super', 'switch', 'synchronized', 'this', 'throw', 'throws',
            'transient', 'try', 'var', 'volatile', 'while', 'yield',
        }),
        types=frozenset({
            'void', 'boolean', 'byte', 'char', 'short', 'int', 'long', 'float',
            'double', 'String', 'Object', 'Integer', 'Long', 'Double',
            'Boolean', 'List', 'ArrayList', 'Map', 'HashMap', 'Set', 'HashSet',
            'Optional', 'Exception', 'RuntimeException',
        }),
        builtins=frozenset({'System', 'Math', 'Arrays', 'Collections', 'Objects'}),
        constants=frozenset({'true', 'false', 'null'}),
        line_comment='//',
        block_comment=True,
        decorators=True,
    ),  # 9
    LangSpec(
        'csharp',
        keywords=frozenset({
            'abstract', 'as', 'async', 'await', 'base', 'break', 'case',
            'catch', 'checked', 'class', 'const', 'continue', 'default',
            'delegate', 'do', 'else', 'enum', 'event', 'explicit', 'extern',
            'finally', 'fixed', 'for', 'foreach', 'goto', 'if', 'implicit',
            'in', 'interface', 'internal', 'is', 'lock', 'namespace', 'new',
            'operator', 'out', 'override', 'params', 'partial', 'private',
            'protected', 'public', 'readonly', 'record', 'ref', 'return',
            'sealed', 'sizeof', 'static', 'struct', 'switch', 'this', 'throw',
            'try', 'typeof', 'unchecked', 'unsafe', 'using', 'var', 'virtual',
            'volatile', 'while', 'yield',
        }),
        types=frozenset({
            'void', 'bool', 'byte', 'sbyte', 'char', 'decimal', 'double',
            'float', 'int', 'uint', 'long', 'ulong', 'short', 'ushort',
            'object', 'string', 'dynamic', 'List', 'Dictionary', 'Task',
        }),
        builtins=frozenset({'Console', 'Math', 'Convert', 'Enumerable'}),
        constants=frozenset({'true', 'false', 'null'}),
        line_comment='//',
        block_comment=True,
        c_preproc=True,
    ),  # 10
    LangSpec(
        'go',
        keywords=frozenset({
            'break', 'case', 'chan', 'const', 'continue', 'default', 'defer',
            'else', 'fallthrough', 'for', 'func', 'go', 'goto', 'if', 'import',
            'interface', 'map', 'package', 'range', 'return', 'select',
            'struct', 'switch', 'type', 'var',
        }),
        types=frozenset({
            'any', 'bool', 'byte', 'comparable', 'complex64', 'complex128',
            'error', 'float32', 'float64', 'int', 'int8', 'int16', 'int32',
            'int64', 'rune', 'string', 'uint', 'uint8', 'uint16', 'uint32',
            'uint64', 'uintptr',
        }),
        builtins=frozenset({
            'append', 'cap', 'clear', 'close', 'complex', 'copy', 'delete',
            'imag', 'len', 'make', 'max', 'min', 'new', 'panic', 'print',
            'println', 'real', 'recover', 'fmt',
        }),
        constants=frozenset({'true', 'false', 'nil', 'iota'}),
        line_comment='//',
        block_comment=True,
        backtick_strings=True,
    ),  # 11
    LangSpec(
        'rust',
        keywords=frozenset({
            'as', 'async', 'await', 'break', 'const', 'continue', 'crate',
            'dyn', 'else', 'enum', 'extern', 'fn', 'for', 'if', 'impl', 'in',
            'let', 'loop', 'match', 'mod', 'move', 'mut', 'pub', 'ref',
            'return', 'self', 'Self', 'static', 'struct', 'super', 'trait',
            'type', 'unsafe', 'use', 'where', 'while',
        }),
        types=frozenset({
            'bool', 'char', 'str', 'i8', 'i16', 'i32', 'i64', 'i128', 'isize',
            'u8', 'u16', 'u32', 'u64', 'u128', 'usize', 'f32', 'f64', 'String',
            'Vec', 'Option', 'Result', 'Box', 'Rc', 'Arc', 'HashMap', 'HashSet',
        }),
        builtins=frozenset({'Some', 'None', 'Ok', 'Err', 'println', 'print', 'format', 'vec', 'panic', 'assert'}),
        constants=frozenset({'true', 'false'}),
        line_comment='//',
        block_comment=True,
        single_strings=False,
    ),  # 12
    LangSpec('html', mode='html'),  # 13
    LangSpec('css', block_comment=True, mode='css'),  # 14
    LangSpec('json', line_comment='//', block_comment=True, mode='json'),  # 15
    LangSpec('yaml', line_comment='#', mode='yaml'),  # 16
    LangSpec('toml', line_comment='#', mode='toml'),  # 17
    LangSpec(
        'php',
        keywords=frozenset({
            'abstract', 'and', 'array', 'as', 'break', 'callable', 'case',
            'catch', 'class', 'clone', 'const', 'continue', 'declare',
            'default', 'do', 'echo', 'else', 'elseif', 'empty', 'endfor',
            'endforeach', 'endif', 'endswitch', 'endwhile', 'enum', 'extends',
            'final', 'finally', 'fn', 'for', 'foreach', 'function', 'global',
            'if', 'implements', 'include', 'include_once', 'instanceof',
            'interface', 'isset', 'match', 'namespace', 'new', 'or', 'print',
            'private', 'protected', 'public', 'readonly', 'require',
            'require_once', 'return', 'static', 'switch', 'throw', 'trait',
            'try', 'unset', 'use', 'var', 'while', 'yield',
        }),
        types=frozenset({'int', 'float', 'string', 'bool', 'array', 'object', 'mixed', 'void', 'never'}),
        builtins=frozenset({'strlen', 'count', 'implode', 'explode', 'var_dump', 'print_r', 'json_encode', 'json_decode'}),
        constants=frozenset({'true', 'false', 'null', 'TRUE', 'FALSE', 'NULL'}),
        line_comment='//',
        block_comment=True,
        dollar_vars=True,
    ),  # 18
    LangSpec(
        'ruby',
        keywords=frozenset({
            'alias', 'and', 'begin', 'break', 'case', 'class', 'def', 'defined?',
            'do', 'else', 'elsif', 'end', 'ensure', 'for', 'if', 'in', 'module',
            'next', 'not', 'or', 'redo', 'rescue', 'retry', 'return', 'self',
            'super', 'then', 'undef', 'unless', 'until', 'when', 'while', 'yield',
        }),
        builtins=frozenset({'puts', 'print', 'p', 'require', 'require_relative', 'attr_reader', 'attr_writer', 'attr_accessor'}),
        constants=frozenset({'true', 'false', 'nil'}),
        line_comment='#',
    ),  # 19
    LangSpec(
        'generic',
        keywords=frozenset({
            'if', 'else', 'for', 'while', 'do', 'return', 'break', 'continue',
            'switch', 'case', 'class', 'struct', 'enum', 'def', 'fn', 'func',
            'function', 'import', 'from', 'export', 'const', 'let', 'var',
            'try', 'catch', 'finally', 'throw', 'new', 'in', 'public',
            'private', 'static', 'void',
        }),
        constants=frozenset({'true', 'false', 'null', 'nil', 'None', 'True', 'False', 'NULL'}),
        line_comment='//',
        block_comment=True,
    ),  # 20
]

LANG_ALIASES: dict[str, int] = {
    '': 0, 'text': 0, 'plaintext': 0, 'txt': 0,
    'python': 1, 'py': 1, 'python3': 1, 'py3': 1,
    'c': 2, 'h': 2,
    'cpp': 3, 'c++': 3, 'cc': 3, 'cxx': 3, 'hpp': 3, 'hh': 3, 'hxx': 3,
    'js': 4, 'javascript': 4, 'jsx': 4, 'mjs': 4, 'cjs': 4,
    'ts': 5, 'typescript': 5, 'tsx': 5,
    'bash': 6, 'sh': 6, 'zsh': 6, 'shell': 6, 'fish': 6, 'shellscript': 6,
    'powershell': 7, 'ps1': 7, 'pwsh': 7,
    'sql': 8, 'sqlite': 8, 'mysql': 8, 'postgres': 8, 'postgresql': 8,
    'java': 9,
    'cs': 10, 'csharp': 10, 'c#': 10,
    'go': 11, 'golang': 11,
    'rust': 12, 'rs': 12,
    'html': 13, 'htm': 13, 'xml': 13, 'svg': 13,
    'css': 14, 'scss': 14, 'sass': 14, 'less': 14,
    'json': 15, 'jsonc': 15,
    'yaml': 16, 'yml': 16,
    'toml': 17, 'ini': 17, 'cfg': 17, 'conf': 17,
    'php': 18,
    'ruby': 19, 'rb': 19,
}


def resolve_lang_id(raw_lang: str) -> int:
    key = (raw_lang or '').strip().lower()
    if not key:
        return 0
    return LANG_ALIASES.get(key, len(LANG_SPECS) - 1)


def parse_fence_open(text: str):
    """Parse an opening code fence line.

    Returns (fence_char, fence_len, raw_lang, marker_span, lang_span) or None.
    Supports ```lang, ~~~lang, and ``lang while ignoring inline code spans.
    """
    match = _TRIPLE_FENCE_RE.match(text)
    if match:
        marker = match.group(2)
        rest = match.group(4)
        if marker[0] == '`' and '`' in rest:
            return None
        marker_span = (match.start(2), match.end(2))
        lang_match = _LANG_TOKEN_RE.match(rest)
        if lang_match:
            lang_start = match.start(4)
            lang_span = (lang_start, lang_start + lang_match.end(1))
            raw_lang = lang_match.group(1)
        else:
            lang_span = None
            raw_lang = ''
        return marker[0], len(marker), raw_lang, marker_span, lang_span

    match = _DOUBLE_BACKTICK_FENCE_RE.match(text)
    if match:
        marker = match.group(2)
        rest = match.group(4)
        marker_span = (match.start(2), match.end(2))
        lang_match = _LANG_TOKEN_RE.match(rest)
        if lang_match:
            lang_start = match.start(4)
            lang_span = (lang_start, lang_start + lang_match.end(1))
            raw_lang = lang_match.group(1)
        else:
            lang_span = None
            raw_lang = ''
        return marker[0], len(marker), raw_lang, marker_span, lang_span

    return None


def is_fence_close(text: str, fence_char: str, fence_len: int) -> bool:
    match = _FENCE_CLOSE_RE.match(text)
    if not match:
        return False
    marker = match.group(2)
    return marker[0] == fence_char and len(marker) >= fence_len


def encode_fence_state(fence_char: str, fence_len: int, lang_id: int, substate: int = 0) -> int:
    char_bit = 1 if fence_char == '~' else 0
    len_bits = max(2, min(fence_len, 7))
    fence_bits = (char_bit << 3) | len_bits
    return FENCE_STATE_BASE + (lang_id << 6) + (fence_bits << 2) + (substate & 0x3)


def decode_fence_state(state: int):
    if state < FENCE_STATE_BASE:
        return None
    val = state - FENCE_STATE_BASE
    substate = val & 0x3
    fence_bits = (val >> 2) & 0xF
    lang_id = val >> 6
    fence_char = '~' if (fence_bits >> 3) else '`'
    fence_len = fence_bits & 0x7
    return fence_char, fence_len, lang_id, substate


def normalize_double_backtick_fences(markdown: str) -> str:
    """Promote paired ``lang ... `` fences to triple+ backticks for Markdown previewers."""
    lines = markdown.split('\n')
    outer_char = ''
    outer_len = 0
    i = 0
    while i < len(lines):
        line = lines[i]
        triple = _TRIPLE_FENCE_RE.match(line)
        if triple:
            marker = triple.group(2)
            rest = triple.group(4)
            if not outer_char:
                if not (marker[0] == '`' and '`' in rest):
                    outer_char = marker[0]
                    outer_len = len(marker)
            elif is_fence_close(line, outer_char, outer_len):
                outer_char = ''
                outer_len = 0
            i += 1
            continue
        if outer_char:
            i += 1
            continue
        dbl = _DOUBLE_BACKTICK_FENCE_RE.match(line)
        if dbl:
            close_idx = -1
            for j in range(i + 1, len(lines)):
                if is_fence_close(lines[j], '`', 2) and lines[j].strip() == '``':
                    close_idx = j
                    break
            if close_idx != -1:
                body = '\n'.join(lines[i + 1:close_idx])
                ticks = '```'
                while ticks in body:
                    ticks += '`'
                indent = dbl.group(1)
                spacing = dbl.group(3)
                info = dbl.group(4)
                close_match = _FENCE_CLOSE_RE.match(lines[close_idx])
                close_indent = close_match.group(1) if close_match else ''
                lines[i] = f'{indent}{ticks}{spacing}{info}'
                lines[close_idx] = f'{close_indent}{ticks}'
                i = close_idx + 1
                continue
        i += 1
    return '\n'.join(lines)


def _scan_quoted(text: str, pos: int, quote: str) -> int:
    n = len(text)
    i = pos + 1
    while i < n:
        ch = text[i]
        if ch == '\\' and i + 1 < n:
            i += 2
            continue
        if ch == quote:
            return i + 1
        i += 1
    return n


def _tokenize_html(text: str, prev_substate: int):
    tokens = []
    n = len(text)
    i = 0
    substate = prev_substate
    if substate == SUBSTATE_BLOCK_COMMENT:
        end = text.find('-->')
        if end == -1:
            return [(0, n, 'comment')], SUBSTATE_BLOCK_COMMENT
        tokens.append((0, end + 3, 'comment'))
        i = end + 3
        substate = SUBSTATE_NORMAL

    for match in re.finditer(r'<!DOCTYPE[^>]*>|<!--[\s\S]*?(?:-->|$)|</?[A-Za-z][^>]*>', text[i:], re.IGNORECASE):
        m_start = i + match.start()
        m_end = i + match.end()
        tok = match.group(0)
        if tok.startswith('<!--'):
            tokens.append((m_start, m_end - m_start, 'comment'))
            if not tok.endswith('-->'):
                return tokens, SUBSTATE_BLOCK_COMMENT
        elif tok.lower().startswith('<!doctype'):
            tokens.append((m_start, m_end - m_start, 'preproc'))
        else:
            tokens.append((m_start, m_end - m_start, 'type'))
            tag_name = re.match(r'</?([A-Za-z0-9:-]+)', tok)
            if tag_name:
                tokens.append((m_start, tag_name.end(), 'keyword'))
            for attr in re.finditer(r'([A-Za-z_:][\w:.-]*)\s*=\s*("[^"]*"|\'[^\']*\'|[^\s>]+)', tok):
                tokens.append((m_start + attr.start(1), len(attr.group(1)), 'variable'))
                tokens.append((m_start + attr.start(2), len(attr.group(2)), 'string'))
    return tokens, substate


def _tokenize_css(text: str, prev_substate: int):
    tokens = []
    n = len(text)
    i = 0
    substate = prev_substate
    if substate == SUBSTATE_BLOCK_COMMENT:
        end = text.find('*/')
        if end == -1:
            return [(0, n, 'comment')], SUBSTATE_BLOCK_COMMENT
        tokens.append((0, end + 2, 'comment'))
        i = end + 2
        substate = SUBSTATE_NORMAL

    while i < n:
        if text.startswith('/*', i):
            end = text.find('*/', i + 2)
            if end == -1:
                tokens.append((i, n - i, 'comment'))
                return tokens, SUBSTATE_BLOCK_COMMENT
            tokens.append((i, end + 2 - i, 'comment'))
            i = end + 2
            continue
        ch = text[i]
        if ch in '"\'':
            end = _scan_quoted(text, i, ch)
            tokens.append((i, end - i, 'string'))
            i = end
            continue
        if ch == '@':
            m = re.match(r'@[A-Za-z-]+', text[i:])
            if m:
                tokens.append((i, m.end(), 'keyword'))
                i += m.end()
                continue
        if ch == '#':
            m = re.match(r'#[0-9A-Fa-f]{3,8}\b', text[i:])
            if m:
                tokens.append((i, m.end(), 'number'))
                i += m.end()
                continue
        if ch.isdigit() or (ch == '.' and i + 1 < n and text[i + 1].isdigit()):
            m = re.match(r'\d*(?:\.\d+)?(?:px|em|rem|%|vh|vw|vmin|vmax|ch|s|ms|deg|fr)?\b', text[i:])
            if m and m.end() > 0:
                tokens.append((i, m.end(), 'number'))
                i += m.end()
                continue
        if ch.isalpha() or ch in '-_.':
            m = re.match(r'([A-Za-z_-][A-Za-z0-9_-]*)(?=\s*:)', text[i:])
            if m:
                tokens.append((i, m.end(1), 'variable'))
                i += m.end(1)
                continue
            m = re.match(r'[.#][A-Za-z_-][A-Za-z0-9_-]*', text[i:])
            if m:
                tokens.append((i, m.end(), 'type'))
                i += m.end()
                continue
        i += 1
    return tokens, substate


def _tokenize_json(text: str, prev_substate: int):
    tokens = []
    n = len(text)
    i = 0
    substate = prev_substate
    if substate == SUBSTATE_BLOCK_COMMENT:
        end = text.find('*/')
        if end == -1:
            return [(0, n, 'comment')], SUBSTATE_BLOCK_COMMENT
        tokens.append((0, end + 2, 'comment'))
        i = end + 2
        substate = SUBSTATE_NORMAL

    while i < n:
        if text.startswith('//', i):
            tokens.append((i, n - i, 'comment'))
            break
        if text.startswith('/*', i):
            end = text.find('*/', i + 2)
            if end == -1:
                tokens.append((i, n - i, 'comment'))
                return tokens, SUBSTATE_BLOCK_COMMENT
            tokens.append((i, end + 2 - i, 'comment'))
            i = end + 2
            continue
        ch = text[i]
        if ch == '"':
            end = _scan_quoted(text, i, '"')
            after = text[end:].lstrip()
            kind = 'variable' if after.startswith(':') else 'string'
            tokens.append((i, end - i, kind))
            i = end
            continue
        if ch == '-' or ch.isdigit():
            m = re.match(r'-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b', text[i:])
            if m:
                tokens.append((i, m.end(), 'number'))
                i += m.end()
                continue
        if ch.isalpha():
            m = re.match(r'\b(?:true|false|null)\b', text[i:])
            if m:
                tokens.append((i, m.end(), 'constant'))
                i += m.end()
                continue
        i += 1
    return tokens, substate


def _tokenize_yaml_or_toml(text: str, mode: str):
    tokens = []
    n = len(text)
    stripped = text.lstrip()
    if stripped.startswith('#'):
        return [(len(text) - len(stripped), len(stripped), 'comment')], SUBSTATE_NORMAL
    if mode == 'toml':
        sec = re.match(r'^(\s*)(\[\[?[^\]\n]+\]?\]?)', text)
        if sec:
            tokens.append((sec.start(2), sec.end(2) - sec.start(2), 'keyword'))
            return tokens, SUBSTATE_NORMAL
    key_match = re.match(r'^(\s*(?:-\s+)?)([A-Za-z0-9_.-]+)(\s*[:=])', text)
    i = 0
    if key_match:
        tokens.append((key_match.start(2), key_match.end(2) - key_match.start(2), 'variable'))
        i = key_match.end(3)
    while i < n:
        ch = text[i]
        if ch == '#' and (i == 0 or text[i - 1].isspace()):
            tokens.append((i, n - i, 'comment'))
            break
        if ch in '"\'':
            end = _scan_quoted(text, i, ch)
            tokens.append((i, end - i, 'string'))
            i = end
            continue
        if ch.isdigit() or (ch == '-' and i + 1 < n and text[i + 1].isdigit()):
            m = re.match(r'-?\d+(?:\.\d+)?\b', text[i:])
            if m:
                tokens.append((i, m.end(), 'number'))
                i += m.end()
                continue
        if ch.isalpha():
            m = re.match(r'\b(?:true|false|null|yes|no|on|off)\b', text[i:], re.IGNORECASE)
            if m:
                tokens.append((i, m.end(), 'constant'))
                i += m.end()
                continue
        i += 1
    return tokens, SUBSTATE_NORMAL


def tokenize_code_line(text: str, lang_id: int, prev_substate: int = SUBSTATE_NORMAL):
    """Tokenize one line inside a fenced code block.

    Returns (tokens, next_substate) where tokens is a list of (start, length, kind).
    """
    if lang_id <= 0 or lang_id >= len(LANG_SPECS):
        return ([(0, len(text), 'plain')] if text else []), SUBSTATE_NORMAL

    spec = LANG_SPECS[lang_id]
    if spec.mode == 'html':
        return _tokenize_html(text, prev_substate)
    if spec.mode == 'css':
        return _tokenize_css(text, prev_substate)
    if spec.mode == 'json':
        return _tokenize_json(text, prev_substate)
    if spec.mode in ('yaml', 'toml'):
        return _tokenize_yaml_or_toml(text, spec.mode)

    tokens = []
    n = len(text)
    i = 0
    substate = prev_substate

    # Continue multiline block comment or Python triple-quoted string
    if substate == SUBSTATE_BLOCK_COMMENT and spec.block_comment:
        end = text.find('*/')
        if end == -1:
            return ([(0, n, 'comment')] if n else []), SUBSTATE_BLOCK_COMMENT
        tokens.append((0, end + 2, 'comment'))
        i = end + 2
        substate = SUBSTATE_NORMAL
    elif substate in (SUBSTATE_PY_TRIPLE_DOUBLE, SUBSTATE_PY_TRIPLE_SINGLE) and spec.triple_strings:
        delim = '"""' if substate == SUBSTATE_PY_TRIPLE_DOUBLE else "'''"
        end = text.find(delim)
        if end == -1:
            return ([(0, n, 'string')] if n else []), substate
        tokens.append((0, end + 3, 'string'))
        i = end + 3
        substate = SUBSTATE_NORMAL

    # C / C++ / C# preprocessor directives at start of line
    if i == 0 and spec.c_preproc:
        pre = re.match(r'^(\s*)(#[ \t]*[A-Za-z_]\w*)', text)
        if pre:
            tokens.append((pre.start(2), pre.end(2) - pre.start(2), 'preproc'))
            i = pre.end(2)
            directive = re.sub(r'\s+', '', pre.group(2)).lower()
            if directive == '#include':
                hdr = re.match(r'[ \t]*(<[^>\n]+>|"[^"\n]+")', text[i:])
                if hdr:
                    tokens.append((i + hdr.start(1), hdr.end(1) - hdr.start(1), 'string'))
                    i += hdr.end(1)

    # Python / Java / TypeScript decorators at start of line
    if i == 0 and spec.decorators:
        dec = re.match(r'^(\s*)(@[A-Za-z_][\w.]*)', text)
        if dec:
            tokens.append((dec.start(2), dec.end(2) - dec.start(2), 'preproc'))
            i = dec.end(2)

    line_comment = spec.line_comment
    kw_set = spec.keywords
    type_set = spec.types
    bi_set = spec.builtins
    const_set = spec.constants
    ci = spec.case_insensitive

    while i < n:
        ch = text[i]

        # Line comment
        if line_comment and text.startswith(line_comment, i):
            tokens.append((i, n - i, 'comment'))
            break

        # Block comment
        if spec.block_comment and text.startswith('/*', i):
            end = text.find('*/', i + 2)
            if end == -1:
                tokens.append((i, n - i, 'comment'))
                return tokens, SUBSTATE_BLOCK_COMMENT
            tokens.append((i, end + 2 - i, 'comment'))
            i = end + 2
            continue

        # Python prefixed strings (f"...", r'...', b"""...""")
        if spec.triple_strings and ch in 'fFrRbBuU':
            pref = re.match(r'[fFrRbBuU]{1,2}(?=["\'])', text[i:])
            if pref:
                q_pos = i + pref.end()
                if text.startswith('"""', q_pos) or text.startswith("'''", q_pos):
                    delim = text[q_pos:q_pos + 3]
                    end = text.find(delim, q_pos + 3)
                    if end == -1:
                        tokens.append((i, n - i, 'string'))
                        return tokens, (SUBSTATE_PY_TRIPLE_DOUBLE if delim == '"""' else SUBSTATE_PY_TRIPLE_SINGLE)
                    tokens.append((i, end + 3 - i, 'string'))
                    i = end + 3
                    continue
                end = _scan_quoted(text, q_pos, text[q_pos])
                tokens.append((i, end - i, 'string'))
                i = end
                continue

        # Triple-quoted Python strings
        if spec.triple_strings and (text.startswith('"""', i) or text.startswith("'''", i)):
            delim = text[i:i + 3]
            end = text.find(delim, i + 3)
            if end == -1:
                tokens.append((i, n - i, 'string'))
                return tokens, (SUBSTATE_PY_TRIPLE_DOUBLE if delim == '"""' else SUBSTATE_PY_TRIPLE_SINGLE)
            tokens.append((i, end + 3 - i, 'string'))
            i = end + 3
            continue

        # Standard quoted strings
        if ch == '"' or (ch == "'" and spec.single_strings) or (ch == '`' and spec.backtick_strings):
            end = _scan_quoted(text, i, ch)
            tokens.append((i, end - i, 'string'))
            i = end
            continue

        # Dollar variables ($VAR, ${HOME}, $1)
        if spec.dollar_vars and ch == '$':
            vm = re.match(r'\$(?:\{[^}\n]+\}|[A-Za-z_]\w*|[0-9@#?*!$-])', text[i:])
            if vm:
                raw_var = vm.group(0)
                lookup_var = raw_var.lower() if ci else raw_var
                kind = 'constant' if lookup_var in const_set else 'variable'
                tokens.append((i, vm.end(), kind))
                i += vm.end()
                continue

        # Numeric literals
        if ch.isdigit() or (ch == '.' and i + 1 < n and text[i + 1].isdigit()):
            nm = re.match(
                r'(?:0[xX][0-9a-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|\d[\d_]*(?:\.[\d_]*)?(?:[eE][+-]?\d+)?|\.\d+(?:[eE][+-]?\d+)?)[uUlLfF]*',
                text[i:],
            )
            if nm and nm.end() > 0:
                tokens.append((i, nm.end(), 'number'))
                i += nm.end()
                continue

        # Identifiers / keywords / types / builtins / function calls
        if ch.isalpha() or ch == '_':
            im = re.match(r'[A-Za-z_][A-Za-z0-9_-]*' if spec.name == 'powershell' else r'[A-Za-z_]\w*', text[i:])
            if im:
                word = im.group(0)
                lookup = word.lower() if ci else word
                end = i + im.end()
                kind = None
                if lookup in kw_set:
                    kind = 'keyword'
                elif lookup in const_set:
                    kind = 'constant'
                elif lookup in type_set:
                    kind = 'type'
                elif lookup in bi_set:
                    kind = 'builtin'
                else:
                    # Highlight function calls and definitions: foo(...)
                    j = end
                    while j < n and text[j] in ' \t':
                        j += 1
                    if j < n and text[j] == '(':
                        kind = 'function'
                if kind:
                    tokens.append((i, end - i, kind))
                i = end
                continue

        i += 1

    return tokens, substate
