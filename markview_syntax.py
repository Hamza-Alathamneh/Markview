"""Per-language fenced code block syntax highlighting for Markview (97+ languages).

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

# Precompiled zero-copy regexes used inside per-line tokenizers (matched at offset i)
_HTML_TAG_RE = re.compile(r'<!DOCTYPE[^>]*>|<!--[\s\S]*?(?:-->|$)|</?[A-Za-z][^>]*>', re.IGNORECASE)
_HTML_TAG_NAME_RE = re.compile(r'</?([A-Za-z0-9:-]+)')
_HTML_ATTR_RE = re.compile(r'([A-Za-z_:][\w:.-]*)\s*=\s*("[^"]*"|\'[^\']*\'|[^\s>]+)')

_CSS_AT_RE = re.compile(r'@[A-Za-z-]+')
_CSS_HEX_RE = re.compile(r'#[0-9A-Fa-f]{3,8}\b')
_CSS_NUM_RE = re.compile(r'\d*(?:\.\d+)?(?:px|em|rem|%|vh|vw|vmin|vmax|ch|s|ms|deg|fr)?\b')
_CSS_PROP_RE = re.compile(r'([A-Za-z_-][A-Za-z0-9_-]*)(?=\s*:)')
_CSS_SEL_RE = re.compile(r'[.#][A-Za-z_-][A-Za-z0-9_-]*')

_JSON_NUM_RE = re.compile(r'-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b')
_JSON_CONST_RE = re.compile(r'(?:true|false|null)\b')

_TOML_SEC_RE = re.compile(r'^(\s*)(\[\[?[^\]\n]+\]?\]?)')
_YAML_KEY_RE = re.compile(r'^(\s*(?:-\s+)?)([A-Za-z0-9_.-]+)(\s*[:=])')
_YAML_NUM_RE = re.compile(r'-?\d+(?:\.\d+)?\b')
_YAML_CONST_RE = re.compile(r'(?:true|false|null|yes|no|on|off)\b', re.IGNORECASE)

_DOCKER_INST_RE = re.compile(r'^(\s*)([A-Za-z]+)\b')
_DOCKER_VAR_RE = re.compile(r'\$(?:\{[^}\n]+\}|[A-Za-z_]\w*)')

_MAKE_TARGET_RE = re.compile(r'^([A-Za-z0-9_./-]+)\s*:')
_MAKE_ASSIGN_RE = re.compile(r'^(\s*)([A-Za-z_][A-Za-z0-9_]*)\s*(?:[:+?]?=)')
_MAKE_DIR_RE = re.compile(r'^(\s*)([A-Za-z_]+)\b')
_MAKE_VAR_RE = re.compile(r'\$(?:\([^)\n]+\)|\{[^}\n]+\}|[@<^*+?])')

_LATEX_CMD_RE = re.compile(r'\\(?:[A-Za-z@]+\*?|[^A-Za-z\s])')

_HTTP_REQ_RE = re.compile(r'^(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS|CONNECT|TRACE)\s+(\S+)(?:\s+(HTTP/[\d.]+))?')
_HTTP_RESP_RE = re.compile(r'^(HTTP/[\d.]+)\s+(\d{3})(.*)$')
_HTTP_HDR_RE = re.compile(r'^([A-Za-z0-9_-]+)(:)(.*)$')

_PREPROC_RE = re.compile(r'^(\s*)(#[ \t]*[A-Za-z_]\w*)')
_INCLUDE_HDR_RE = re.compile(r'[ \t]*(<[^>\n]+>|"[^"\n]+")')
_DEC_START_RE = re.compile(r'^(\s*)(@[A-Za-z_][\w.]*)')
_DEC_INLINE_RE = re.compile(r'@[A-Za-z_][\w.]*')
_PY_PREF_RE = re.compile(r'[fFrRbBuU]{1,2}(?=["\'])')
_VAR_RE = re.compile(r'\$(?:\{[^}\n]+\}|[A-Za-z_]\w*|[0-9@#?*!$-])')
_NUM_RE = re.compile(
    r'(?:0[xX][0-9a-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|\d[\d_]*(?:\.[\d_]*)?(?:[eE][+-]?\d+)?|\.\d+(?:[eE][+-]?\d+)?)[uUlLfF]*'
)
_IDENT_RE = re.compile(r'[A-Za-z_]\w*[!?]?')
_HYPHEN_IDENT_RE = re.compile(r'[A-Za-z_][A-Za-z0-9_-]*[!?]?')


@dataclass(frozen=True)
class LangSpec:
    name: str
    description: str = ''
    aliases: tuple[str, ...] = ()
    keywords: frozenset[str] = frozenset()
    types: frozenset[str] = frozenset()
    builtins: frozenset[str] = frozenset()
    constants: frozenset[str] = frozenset()
    line_comment: str = ''
    line_comment_alt: str = ''
    block_comment_open: str = ''
    block_comment_close: str = ''
    triple_strings: bool = False
    backtick_strings: bool = False
    single_strings: bool = True
    c_preproc: bool = False
    decorators: bool = False
    dollar_vars: bool = False
    case_insensitive: bool = False
    hyphen_idents: bool = False
    mode: str = 'code'


def _fs(words: str) -> frozenset[str]:
    return frozenset(words.split())


def _lang(
    name: str,
    description: str,
    aliases: tuple[str, ...] = (),
    *,
    kw: str = '',
    ty: str = '',
    bi: str = '',
    con: str = '',
    lc: str = '',
    lc2: str = '',
    bc: tuple[str, str] = ('', ''),
    c_comments: bool = False,
    triple: bool = False,
    backtick: bool = False,
    single: bool = True,
    preproc: bool = False,
    dec: bool = False,
    dollar: bool = False,
    ci: bool = False,
    hyphen: bool = False,
    mode: str = 'code',
) -> LangSpec:
    if c_comments:
        lc = lc or '//'
        bc = bc if bc[0] else ('/*', '*/')
    return LangSpec(
        name=name,
        description=description,
        aliases=aliases,
        keywords=_fs(kw),
        types=_fs(ty),
        builtins=_fs(bi),
        constants=_fs(con),
        line_comment=lc,
        line_comment_alt=lc2,
        block_comment_open=bc[0],
        block_comment_close=bc[1],
        triple_strings=triple,
        backtick_strings=backtick,
        single_strings=single,
        c_preproc=preproc,
        decorators=dec,
        dollar_vars=dollar,
        case_insensitive=ci,
        hyphen_idents=hyphen,
        mode=mode,
    )


LANG_SPECS: list[LangSpec] = [
    # 0: plain text (must stay index 0)
    _lang('plaintext', 'Plain text', ('text', 'txt', 'plain')),

    # ---- Core & Popular Languages ----
    _lang(
        'python', 'Python source', ('py', 'python3', 'py3', 'pyi', 'cython', 'pyx'),
        kw='and as assert async await break case class continue def del elif else except finally '
           'for from global if import in is lambda match nonlocal not or pass raise return try while with yield',
        ty='int float str bool bytes bytearray list tuple dict set frozenset object type complex memoryview '
           'Exception ValueError TypeError KeyError IndexError AttributeError RuntimeError OSError '
           'FileNotFoundError Optional Union Any List Dict Tuple Set Callable Iterable Sequence',
        bi='print len range enumerate zip map filter sum min max abs sorted reversed open input '
           'isinstance issubclass hasattr getattr setattr delattr super id repr format any all chr ord '
           'hex bin oct round pow dir vars callable iter next hash eval exec compile staticmethod classmethod property',
        con='True False None self cls Ellipsis NotImplemented',
        lc='#', triple=True, dec=True,
    ),
    _lang(
        'c', 'C source', ('h',),
        kw='auto break case const continue default do else enum extern for goto if inline register '
           'restrict return sizeof static struct switch typedef union volatile while '
           '_Alignas _Alignof _Atomic _Generic _Noreturn _Static_assert _Thread_local typeof constexpr',
        ty='void char short int long float double signed unsigned bool _Bool size_t ssize_t ptrdiff_t '
           'intptr_t uintptr_t int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t '
           'FILE time_t pid_t off_t socklen_t',
        bi='printf fprintf sprintf snprintf scanf sscanf fgets fputs puts putchar getchar fopen fclose '
           'fread fwrite malloc calloc realloc free memcpy memmove memset memcmp strlen strcpy strncpy '
           'strcat strcmp strncmp strchr strstr atoi strtol exit abort assert qsort bsearch perror strerror',
        con='NULL nullptr EOF true false stdin stdout stderr EXIT_SUCCESS EXIT_FAILURE INT_MAX INT_MIN',
        c_comments=True, preproc=True,
    ),
    _lang(
        'cpp', 'C++ source', ('c++', 'cc', 'cxx', 'hpp', 'hh', 'hxx', 'ino', 'arduino'),
        kw='alignas alignof and asm auto break case catch class concept const consteval constexpr constinit '
           'continue co_await co_return co_yield decltype default delete do else enum explicit export extern '
           'final for friend goto if inline mutable namespace new noexcept operator override private '
           'protected public register requires return sizeof static static_cast dynamic_cast '
           'reinterpret_cast const_cast struct switch template this throw try typedef typeid typename '
           'union using virtual volatile while',
        ty='void bool char wchar_t char8_t char16_t char32_t short int long float double signed unsigned '
           'size_t int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t string string_view '
           'wstring vector map unordered_map set unordered_set array deque list pair tuple optional variant '
           'expected unique_ptr shared_ptr weak_ptr span ostream istream fstream stringstream function '
           'thread mutex atomic FILE',
        bi='std cout cin cerr clog endl move forward make_unique make_shared sort find begin end printf '
           'malloc free memcpy memset strlen assert exit println print format',
        con='true false nullptr NULL EOF',
        c_comments=True, preproc=True,
    ),
    _lang(
        'javascript', 'JavaScript source', ('js', 'jsx', 'mjs', 'cjs', 'node'),
        kw='async await break case catch class const continue debugger default delete do else export '
           'extends finally for from function get if import in instanceof let new of return set static '
           'super switch this throw try typeof var void while with yield',
        ty='Array Object String Number Boolean Map Set WeakMap WeakSet Promise Date RegExp Error '
           'TypeError Symbol BigInt JSON Math URL HTMLElement Uint8Array Buffer',
        bi='console window document fetch setTimeout setInterval clearTimeout clearInterval parseInt '
           'parseFloat isNaN isFinite require module exports process alert confirm prompt localStorage '
           'sessionStorage encodeURIComponent decodeURIComponent',
        con='true false null undefined NaN Infinity',
        c_comments=True, backtick=True,
    ),
    _lang(
        'typescript', 'TypeScript source', ('ts', 'tsx', 'mts', 'cts'),
        kw='abstract as asserts async await break case catch class const continue declare default delete '
           'do else enum export extends finally for from function get if implements import in infer '
           'instanceof interface is keyof let namespace new of override private protected public readonly '
           'return satisfies set static super switch this throw try type typeof using var void while yield',
        ty='any unknown never string number boolean object symbol bigint Array Record Partial Required '
           'Readonly Pick Omit Exclude Extract NonNullable ReturnType Parameters Promise Map Set Date Awaited',
        bi='console window document fetch setTimeout setInterval JSON Math',
        con='true false null undefined NaN Infinity',
        c_comments=True, backtick=True, dec=True,
    ),
    _lang(
        'rust', 'Rust source', ('rs',),
        kw='as async await break const continue crate dyn else enum extern fn for if impl in let loop '
           'match mod move mut pub ref return self Self static struct super trait type unsafe use where while',
        ty='bool char str i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize f32 f64 String Vec Option '
           'Result Box Rc Arc Mutex RwLock Cell RefCell HashMap HashSet BTreeMap BTreeSet Path PathBuf Pin Cow',
        bi='Some None Ok Err println eprintln print format vec panic assert assert_eq assert_ne dbg todo '
           'unimplemented unreachable matches include_str',
        con='true false',
        c_comments=True, single=False,
    ),
    _lang(
        'go', 'Go source', ('golang',),
        kw='break case chan const continue default defer else fallthrough for func go goto if import '
           'interface map package range return select struct switch type var',
        ty='any bool byte comparable complex64 complex128 error float32 float64 int int8 int16 int32 '
           'int64 rune string uint uint8 uint16 uint32 uint64 uintptr',
        bi='append cap clear close complex copy delete imag len make max min new panic print println '
           'real recover fmt errors context http sync',
        con='true false nil iota',
        c_comments=True, backtick=True,
    ),
    _lang(
        'java', 'Java source', (),
        kw='abstract assert break case catch class const continue default do else enum extends final '
           'finally for if implements import instanceof interface native new package permits private '
           'protected public record return sealed static super switch synchronized this throw throws '
           'transient try var volatile when while yield',
        ty='void boolean byte char short int long float double String Object Integer Long Double Boolean '
           'Character List ArrayList Map HashMap Set HashSet Queue Optional Stream CompletableFuture '
           'Exception RuntimeException Thread',
        bi='System Math Arrays Collections Objects Files Paths',
        con='true false null',
        c_comments=True, triple=True, dec=True,
    ),
    _lang(
        'csharp', 'C# source', ('cs', 'c#', 'dotnet'),
        kw='abstract as async await base break case catch checked class const continue default delegate '
           'do else enum event explicit extern file finally fixed for foreach get goto if implicit in '
           'init interface internal is lock namespace new operator out override params partial private '
           'protected public readonly record ref required return scoped sealed set sizeof stackalloc '
           'static struct switch this throw try typeof unchecked unsafe using var virtual volatile when '
           'where while with yield',
        ty='void bool byte sbyte char decimal double float int uint nint nuint long ulong short ushort '
           'object string dynamic List Dictionary HashSet IEnumerable IQueryable Task ValueTask Span '
           'ReadOnlySpan Exception Guid DateTime',
        bi='Console Math Convert Enumerable String File Path JsonSerializer',
        con='true false null',
        c_comments=True, preproc=True,
    ),

    # ---- JVM, Apple & Mobile ----
    _lang(
        'kotlin', 'Kotlin source', ('kt', 'kts'),
        kw='abstract actual annotation as break by catch class companion const constructor continue '
           'crossinline data do else enum expect external final finally for fun get if import in infix '
           'init inline inner interface internal is lateinit noinline object open operator out override '
           'package private protected public reified return sealed set super suspend tailrec this throw '
           'try typealias val var vararg when where while',
        ty='Unit Nothing Any Boolean Byte Short Int Long Float Double Char String Array List MutableList '
           'Map MutableMap Set MutableSet Pair Triple Result Flow Sequence',
        bi='println print listOf mutableListOf mapOf mutableMapOf setOf arrayOf emptyList run let also '
           'apply with require check error TODO lazy launch async',
        con='true false null',
        c_comments=True, triple=True, backtick=True, dec=True, dollar=True,
    ),
    _lang(
        'swift', 'Swift source', (),
        kw='actor as associatedtype async await break case catch class continue default defer deinit do '
           'else enum extension fallthrough fileprivate for func guard if import in indirect infix init '
           'inout internal is lazy let mutating nonmutating open operator optional override postfix prefix '
           'private protocol public repeat required rethrows return self Self some static struct subscript '
           'super switch throw throws try typealias unowned var weak where while',
        ty='Void Bool Int Int8 Int16 Int32 Int64 UInt Float Double Character String Array Dictionary Set '
           'Optional Result Error Any AnyObject Never Task View Data URL',
        bi='print debugPrint fatalError precondition assert min max abs zip stride',
        con='true false nil',
        c_comments=True, triple=True, dec=True,
    ),
    _lang(
        'dart', 'Dart / Flutter source', ('flutter',),
        kw='abstract as assert async await base break case catch class const continue covariant default '
           'deferred do else enum export extends extension external factory final finally for Function get '
           'hide if implements import in interface is late library mixin new on operator part required '
           'rethrow return sealed set show static super switch sync this throw try typedef var when while '
           'with yield',
        ty='void dynamic Object Never bool int double num String List Map Set Iterable Future Stream '
           'Duration DateTime Widget StatelessWidget StatefulWidget BuildContext State',
        bi='print identical runApp setState',
        con='true false null',
        c_comments=True, triple=True, dec=True, dollar=True,
    ),
    _lang(
        'scala', 'Scala source', ('sc', 'sbt'),
        kw='abstract case catch class def derives do else end enum export extends extension final finally '
           'for forSome given if implicit import inline lazy match new object opaque open override package '
           'private protected return sealed super then this throw trait transparent try type using val var '
           'while with yield',
        ty='Unit Any AnyVal AnyRef Nothing Boolean Byte Short Int Long Float Double Char String List Seq '
           'Vector Map Set Option Some None Either Try Future',
        bi='println print require assert List Vector Map Set Option',
        con='true false null',
        c_comments=True, triple=True, backtick=True, dec=True, dollar=True,
    ),
    _lang(
        'groovy', 'Groovy / Gradle script', ('gradle',),
        kw='abstract as assert break case catch class const continue def default do else enum extends '
           'final finally for if implements import in instanceof interface new package private protected '
           'public return static super switch this throw throws trait try var while',
        ty='void boolean byte char short int long float double String Object List Map Closure',
        bi='println print plugins dependencies repositories task implementation testImplementation',
        con='true false null',
        c_comments=True, triple=True, dec=True, dollar=True,
    ),
    _lang(
        'objc', 'Objective-C source', ('objective-c', 'objectivec', 'obj-c', 'mm'),
        kw='auto break case const continue default do else enum extern for goto if inline return sizeof '
           'static struct switch typedef union volatile while self super nonatomic atomic strong weak '
           'copy assign readonly readwrite',
        ty='void char short int long float double BOOL NSInteger NSUInteger CGFloat id Class SEL IMP '
           'instancetype NSObject NSString NSArray NSMutableArray NSDictionary NSNumber NSData NSURL NSError',
        bi='NSLog alloc init release retain autorelease dispatch_async',
        con='YES NO nil Nil NULL true false',
        c_comments=True, preproc=True, dec=True,
    ),

    # ---- Systems & Low-Level Languages ----
    _lang(
        'zig', 'Zig source', (),
        kw='addrspace align allowzero and anyframe anytype asm async await break callconv catch comptime '
           'const continue defer else enum errdefer error export extern fn for if inline linksection '
           'noalias noinline nosuspend opaque or orelse packed pub resume return struct suspend switch '
           'test threadlocal try union unreachable var volatile while',
        ty='void bool noreturn type anyerror comptime_int comptime_float i8 i16 i32 i64 i128 isize '
           'u8 u16 u32 u64 u128 usize f16 f32 f64 f128 c_int c_uint c_char c_void',
        bi='std debug mem heap fs io fmt testing',
        con='true false null undefined',
        lc='//', dec=True,
    ),
    _lang(
        'd', 'D source', ('dlang',),
        kw='abstract alias align asm assert auto break case cast catch class const continue debug default '
           'delegate delete deprecated do else enum export extern final finally for foreach '
           'foreach_reverse function goto if immutable import in inout interface invariant is lazy mixin '
           'module new nothrow out override package pragma private protected public pure ref return scope '
           'shared static struct super switch synchronized template this throw try typeid typeof union '
           'unittest version while with',
        ty='void bool byte ubyte short ushort int uint long ulong float double real char wchar dchar string size_t',
        bi='writeln writefln write writef to format enforce',
        con='true false null',
        c_comments=True, backtick=True, dec=True,
    ),
    _lang(
        'nim', 'Nim source', ('nimrod',),
        kw='addr and as asm bind block break case cast concept const continue converter defer discard '
           'distinct div do elif else end enum except export finally for from func if import in include '
           'interface is isnot iterator let macro method mixin mod nil not notin object of or out proc '
           'ptr raise ref return shl shr static template try tuple type using var when while xor yield',
        ty='void bool char string cstring int int8 int16 int32 int64 uint uint8 uint16 uint32 uint64 '
           'float float32 float64 seq array openArray Table Option Result',
        bi='echo len add newSeq fmt quit assert doAssert high low',
        con='true false nil',
        lc='#', bc=('#[', ']#'), triple=True, backtick=True,
    ),
    _lang(
        'v', 'V (Vlang) source', ('vlang',),
        kw='as asm assert atomic break const continue defer else enum fn for go goto if import in '
           'interface is isreftype lock match module mut none or pub return rlock select shared sizeof '
           'spawn static struct type typeof union unsafe volatile',
        ty='bool string rune i8 i16 int i64 isize u8 u16 u32 u64 usize f32 f64 voidptr byteptr any',
        bi='println print eprintln panic exit dump',
        con='true false none nil',
        c_comments=True, backtick=True,
    ),
    _lang(
        'odin', 'Odin source', (),
        kw='asm auto_cast bit_set break case cast context continue defer distinct do dynamic else enum '
           'fallthrough for foreign if import in map matrix not_in or_break or_continue or_else '
           'or_return package proc return struct switch transmute typeid union using when where',
        ty='bool b8 b16 b32 b64 int uint uintptr i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f16 f32 f64 '
           'rune string cstring rawptr any',
        bi='fmt println printf make delete append len cap new free panic assert',
        con='true false nil',
        c_comments=True, backtick=True,
    ),
    _lang(
        'fortran', 'Fortran source', ('f90', 'f95', 'f03', 'f08', 'f77', 'for', 'f'),
        kw='program end subroutine function module use implicit none contains call return if then else '
           'elseif endif do enddo while cycle exit select case where forall allocate deallocate intent '
           'in out inout parameter dimension allocatable pointer target optional save public private '
           'interface type class extends abstract pure elemental recursive stop open close read write '
           'print format data common equivalence only result',
        ty='integer real double precision complex logical character',
        bi='abs sqrt sin cos exp log sum maxval minval size shape matmul dot_product trim len',
        con='.true. .false. true false',
        lc='!', ci=True,
    ),
    _lang(
        'ada', 'Ada source', ('adb', 'ads'),
        kw='abort abs abstract accept access aliased all and array at begin body case constant declare '
           'delay delta digits do else elsif end entry exception exit for function generic goto if in '
           'interface is limited loop mod new not null of or others out overriding package pragma private '
           'procedure protected raise range record rem renames requeue return reverse select separate '
           'some subtype synchronized tagged task terminate then type until use when while with xor',
        ty='integer natural positive float boolean character string duration',
        bi='put_line put get_line ada text_io',
        con='true false null',
        lc='--', ci=True,
    ),
    _lang(
        'pascal', 'Pascal / Delphi source', ('pas', 'delphi', 'dpr', 'objectpascal'),
        kw='and array as asm begin case class const constructor destructor div do downto else end except '
           'exports file finalization finally for function goto if implementation in inherited '
           'initialization inline interface is label library mod nil not object of or out packed '
           'procedure program property raise record repeat set shl shr then threadvar to try type unit '
           'until uses var while with xor',
        ty='integer cardinal real double extended boolean char string byte word pointer tobject',
        bi='writeln write readln read length setlength inc dec ord chr new dispose format',
        con='true false nil',
        lc='//', bc=('(*', '*)'), ci=True,
    ),
    _lang(
        'cobol', 'COBOL source', ('cob', 'cbl'),
        kw='identification environment data procedure division section program-id working-storage '
           'linkage file-control select assign fd pic picture value move to from add subtract multiply '
           'divide giving compute if then else end-if evaluate when other end-evaluate perform until '
           'varying times end-perform call using returning open close read write rewrite delete display '
           'accept stop run exit goback copy occurs redefines indexed by not and or',
        ty='comp comp-3 binary packed-decimal numeric alphabetic',
        con='zero zeros zeroes space spaces high-values low-values true false',
        lc='*>', ci=True, hyphen=True,
    ),
    _lang(
        'vb', 'Visual Basic / VB.NET / VBA', ('vbnet', 'vb.net', 'visualbasic', 'vba', 'vbs', 'vbscript'),
        kw='addhandler addressof alias and andalso as async await byref byval call case catch class '
           'const continue declare default delegate dim do each else elseif end enum erase error event '
           'exit finally for friend function get goto handles if implements imports in inherits interface '
           'is isnot let loop me mod module mustinherit mustoverride mybase namespace new next not '
           'notinheritable notoverridable of on operator option optional or orelse overloads overridable '
           'overrides paramarray partial private property protected public raiseevent readonly redim '
           'resume return select set shadows shared static step stop structure sub synclock then throw '
           'to try typeof until using wend when while with withevents writeonly xor',
        ty='boolean byte char date decimal double integer long object sbyte short single string '
           'uinteger ulong ushort variant',
        bi='console msgbox inputbox len mid left right trim cstr cint cdbl ubound lbound',
        con='true false nothing null empty',
        lc="'", single=False, ci=True,
    ),
    _lang(
        'assembly', 'Assembly (x86/ARM/RISC-V/MIPS)',
        ('asm', 'nasm', 'masm', 'gas', 'x86', 'x86asm', 'x64', 'arm', 'armasm', 'arm64', 'aarch64', 'riscv', 'mips', 's'),
        kw='mov movzx movsx movq movl movw movb lea push pop add sub mul imul div idiv inc dec neg and '
           'or xor not shl shr sal sar rol ror cmp test jmp je jne jz jnz jg jge jl jle ja jae jb jbe '
           'call ret retn iret syscall sysenter int nop hlt ldr str ldp stp adr adrp bl blr br cbz cbnz '
           'b beq bne blt bge svc li la lw sw addi jal jalr ecall section segment global extern bits org '
           'db dw dd dq resb resw resd resq equ times proc endp macro endm',
        ty='byte word dword qword tword oword ptr offset rax rbx rcx rdx rsi rdi rbp rsp rip '
           'r8 r9 r10 r11 r12 r13 r14 r15 eax ebx ecx edx esi edi ebp esp ax bx cx dx al ah bl bh cl ch '
           'dl dh xmm0 xmm1 xmm2 xmm3 ymm0 ymm1 x0 x1 x2 x3 x8 x29 x30 sp lr pc r0 r1 r2 r3 a0 a1 t0 t1 '
           's0 s1 ra zero',
        lc=';', lc2='#', bc=('/*', '*/'), preproc=True, dollar=True, ci=True,
    ),
    _lang(
        'llvm', 'LLVM IR', ('ll', 'llvm-ir'),
        kw='define declare global constant private internal external dso_local local_unnamed_addr '
           'unnamed_addr align type opaque ret br switch indirectbr invoke resume unreachable add fadd '
           'sub fsub mul fmul udiv sdiv fdiv urem srem shl lshr ashr and or xor alloca load store '
           'getelementptr inbounds trunc zext sext bitcast ptrtoint inttoptr icmp fcmp phi select call '
           'tail to label nsw nuw exact eq ne ugt uge ult ule sgt sge slt sle nounwind readonly '
           'nocapture noundef entry',
        ty='void i1 i8 i16 i32 i64 i128 half float double ptr metadata token',
        con='true false null undef poison zeroinitializer',
        lc=';', dec=True,
    ),
    _lang(
        'wasm', 'WebAssembly Text (WAT)', ('wat', 'wast', 'webassembly'),
        kw='module func param result local global memory table elem data import export start type mut '
           'block loop if then else end br br_if br_table return call call_indirect drop select nop '
           'unreachable offset align',
        ty='i32 i64 f32 f64 v128 funcref externref',
        lc=';;', bc=('(;', ';)'), dollar=True,
    ),
    _lang(
        'cuda', 'CUDA C/C++', ('cu', 'cuh'),
        kw='__global__ __device__ __host__ __shared__ __constant__ __managed__ __restrict__ '
           '__forceinline__ __noinline__ auto break case class const constexpr continue default do else '
           'enum extern for if inline namespace new delete private protected public return sizeof static '
           'struct switch template this typedef typename union using virtual volatile while',
        ty='void bool char short int long float double unsigned size_t dim3 float2 float3 float4 '
           'int2 int3 int4 cudaError_t cudaStream_t cudaEvent_t half',
        bi='threadIdx blockIdx blockDim gridDim warpSize __syncthreads __syncwarp atomicAdd atomicSub '
           'atomicCAS cudaMalloc cudaFree cudaMemcpy cudaDeviceSynchronize cudaGetLastError printf',
        con='true false nullptr NULL cudaMemcpyHostToDevice cudaMemcpyDeviceToHost cudaSuccess',
        c_comments=True, preproc=True,
    ),
    _lang(
        'glsl', 'GLSL / HLSL / WGSL shader', ('hlsl', 'wgsl', 'vert', 'frag', 'geom', 'comp', 'shader'),
        kw='attribute const uniform varying buffer shared layout in out inout flat smooth noperspective '
           'invariant precision highp mediump lowp struct if else for while do switch case default break '
           'continue discard return fn let var cbuffer register technique pass location binding',
        ty='void bool int uint float double f32 i32 u32 vec2 vec3 vec4 ivec2 ivec3 ivec4 uvec2 uvec3 '
           'uvec4 bvec2 bvec3 bvec4 mat2 mat3 mat4 float2 float3 float4 float4x4 sampler2D sampler3D '
           'samplerCube texture_2d sampler',
        bi='gl_Position gl_FragCoord gl_FragColor gl_VertexID gl_InstanceID texture texture2D mix lerp '
           'clamp smoothstep step dot cross normalize length distance reflect refract pow abs sin cos '
           'tan sqrt min max floor ceil fract',
        con='true false',
        c_comments=True, preproc=True, dec=True,
    ),
    _lang(
        'verilog', 'Verilog / SystemVerilog', ('vlg', 'sv', 'systemverilog'),
        kw='module endmodule input output inout wire reg logic bit byte shortint int longint integer '
           'real parameter localparam typedef struct packed enum union assign always always_ff '
           'always_comb always_latch initial begin end if else case casex casez default endcase for '
           'while repeat forever function endfunction task endtask generate endgenerate genvar posedge '
           'negedge interface endinterface modport package endpackage import class endclass return',
        bi='$display $monitor $finish $stop $time $clog2 $signed $unsigned',
        c_comments=True, dollar=True,
    ),
    _lang(
        'vhdl', 'VHDL hardware description', ('vhd',),
        kw='library use entity is port generic end architecture of begin signal variable constant type '
           'subtype record array range process if then elsif else case when others for loop while '
           'generate component map in out inout buffer downto to and or nand nor xor xnor not sll srl '
           'sla sra rol ror function procedure package body return wait until assert report severity '
           'with select after null all',
        ty='std_logic std_logic_vector std_ulogic unsigned signed integer natural positive boolean bit '
           'bit_vector time',
        bi='rising_edge falling_edge to_integer to_unsigned to_signed resize',
        con='true false',
        lc='--', single=False, ci=True,
    ),

    # ---- Web, Scripting & Smart Contracts ----
    _lang(
        'php', 'PHP source', ('phtml', 'php3', 'php4', 'php5', 'php8'),
        kw='abstract and array as break callable case catch class clone const continue declare default '
           'do echo else elseif empty endfor endforeach endif endswitch endwhile enum extends final '
           'finally fn for foreach function global goto if implements include include_once instanceof '
           'interface isset list match namespace new or print private protected public readonly require '
           'require_once return static switch throw trait try unset use var while xor yield',
        ty='int float string bool array object mixed void never iterable self parent',
        bi='strlen count implode explode var_dump print_r json_encode json_decode array_map '
           'array_filter array_merge in_array sprintf preg_match file_get_contents header',
        con='true false null TRUE FALSE NULL',
        lc='//', lc2='#', bc=('/*', '*/'), dollar=True,
    ),
    _lang(
        'ruby', 'Ruby source', ('rb', 'rake', 'gemspec', 'irb'),
        kw='alias and begin break case class def defined? do else elsif end ensure for if in module '
           'next not or redo rescue retry return self super then undef unless until when while yield '
           'private protected public',
        ty='String Integer Float Array Hash Symbol Object Module Class Proc Regexp File IO Time',
        bi='puts print p pp gets require require_relative include extend prepend attr_reader '
           'attr_writer attr_accessor raise lambda proc',
        con='true false nil __FILE__ __LINE__',
        lc='#', bc=('=begin', '=end'), backtick=True,
    ),
    _lang(
        'perl', 'Perl / Raku source', ('pl', 'pm', 'raku', 'perl6'),
        kw='my our local state sub use no require package if elsif else unless while until for foreach '
           'do next last redo goto return given when default and or not xor eq ne lt gt le ge cmp '
           'BEGIN END class method has role try catch',
        bi='print say printf sprintf chomp chop split join push pop shift unshift splice map grep sort '
           'reverse keys values each exists delete defined undef open close die warn eval length substr '
           'index ref bless scalar',
        con='undef True False Nil',
        lc='#', backtick=True, dollar=True,
    ),
    _lang(
        'lua', 'Lua / Luau source', ('luau',),
        kw='and break do else elseif end for function goto if in local not or repeat return then until '
           'while continue export type',
        bi='print pairs ipairs next type tonumber tostring require pcall xpcall error assert select '
           'setmetatable getmetatable rawget rawset table string math io os coroutine utf8',
        con='true false nil',
        lc='--', bc=('--[[', ']]'),
    ),
    _lang(
        'crystal', 'Crystal source', ('cr',),
        kw='abstract alias annotation as as? asm begin break case class def do else elsif end ensure '
           'enum extend for fun if in include instance_sizeof is_a? lib macro module next nil? of out '
           'pointerof private protected require rescue responds_to? return select self sizeof spawn '
           'struct super then type typeof uninitialized union unless until verbatim when while with yield',
        ty='Int8 Int16 Int32 Int64 UInt8 UInt32 UInt64 Float32 Float64 Bool Char String Symbol Array '
           'Hash Tuple NamedTuple Channel Nil',
        bi='puts print p pp raise property getter setter',
        con='true false nil',
        lc='#',
    ),
    _lang(
        'coffeescript', 'CoffeeScript source', ('coffee',),
        kw='and by catch class delete do else extends finally for if in instanceof is isnt loop new no '
           'not of off on or own return super switch then this throw try typeof unless until when while '
           'yes yield await import export from default',
        bi='console window document require module exports Math JSON',
        con='true false null undefined yes no on off',
        lc='#', bc=('###', '###'), triple=True,
    ),
    _lang(
        'gdscript', 'GDScript (Godot)', ('gd', 'godot'),
        kw='and as assert await break breakpoint class class_name const continue elif else enum extends '
           'for func if in is match not or pass preload return self signal static super trait var while yield',
        ty='void bool int float String StringName Vector2 Vector3 Vector4 Color Rect2 Transform2D '
           'Transform3D Node Node2D Node3D Control CharacterBody2D CharacterBody3D Array Dictionary '
           'PackedScene Resource',
        bi='print prints push_error push_warning range len load lerp clamp abs min max get_node queue_free',
        con='true false null PI TAU INF NAN',
        lc='#', triple=True, dec=True,
    ),
    _lang(
        'solidity', 'Solidity smart contract', ('sol',),
        kw='pragma solidity import as from contract interface library abstract is struct enum event '
           'error modifier function constructor fallback receive returns return public private internal '
           'external pure view payable constant immutable virtual override memory storage calldata '
           'mapping if else for while do break continue try catch emit revert require assert new delete '
           'using unchecked assembly indexed anonymous',
        ty='address bool string bytes bytes1 bytes4 bytes32 uint uint8 uint16 uint32 uint64 uint128 '
           'uint256 int int8 int256',
        bi='msg block tx abi keccak256 sha256 ecrecover selfdestruct',
        con='true false wei gwei ether seconds minutes hours days',
        c_comments=True,
    ),
    _lang(
        'move', 'Move smart contract', (),
        kw='module script use fun public entry friend native struct has copy drop store key const let '
           'mut if else while loop break continue return abort acquires as move spec invariant ensures requires',
        ty='bool u8 u16 u32 u64 u128 u256 address signer vector',
        bi='borrow_global borrow_global_mut move_to move_from exists assert',
        con='true false',
        c_comments=True,
    ),
    _lang(
        'cairo', 'Cairo (Starknet)', (),
        kw='mod use fn pub struct enum trait impl of for const let mut ref if else match loop while '
           'break continue return extern type nopanic implicits self',
        ty='felt252 bool u8 u16 u32 u64 u128 u256 i32 i64 i128 ContractAddress Array Span Option Result ByteArray',
        bi='assert panic println Some None Ok Err',
        con='true false',
        c_comments=True, single=False,
    ),
    _lang(
        'vyper', 'Vyper smart contract', ('vy',),
        kw='def struct event enum flag interface implements uses initializes exports import from as if '
           'elif else for in break continue pass return raise assert log and or not public immutable '
           'constant transient indexed',
        ty='address bool uint8 uint256 int128 int256 decimal bytes32 Bytes String HashMap DynArray',
        bi='msg block tx self send raw_call keccak256 empty len concat convert range',
        con='True False',
        lc='#', triple=True, dec=True,
    ),
    _lang(
        'tcl', 'Tcl / Tk script', ('tk',),
        kw='proc set unset global upvar variable namespace if then elseif else for foreach while break '
           'continue switch return catch try finally throw package source eval uplevel expr',
        bi='puts gets open close read list lindex llength lappend lsort dict string regexp regsub '
           'format array file info clock',
        con='true false',
        lc='#', dollar=True,
    ),
    _lang(
        'awk', 'AWK script', ('gawk', 'mawk'),
        kw='BEGIN END BEGINFILE ENDFILE function func if else while do for in break continue next '
           'nextfile exit return delete print printf getline',
        bi='NR NF FS OFS RS ORS FNR FILENAME ARGC ARGV ENVIRON length substr index split sub gsub match '
           'sprintf tolower toupper int sqrt sin cos rand srand system close',
        lc='#', dollar=True,
    ),
    _lang(
        'vimscript', 'Vim script (VimL)', ('vim', 'viml'),
        kw='let unlet set setlocal function endfunction def enddef return call if elseif else endif for '
           'in endfor while endwhile break continue try catch finally endtry throw augroup autocmd '
           'command map nmap vmap imap nnoremap vnoremap inoremap cnoremap highlight syntax source '
           'execute echo echom echoerr silent plug vim9script',
        bi='expand exists has empty len getline setline bufnr winnr filereadable printf substitute '
           'match split join',
        con='v:true v:false v:null true false',
        lc='#', dollar=True,
    ),

    # ---- Functional, Logic & Proof Languages ----
    _lang(
        'haskell', 'Haskell source', ('hs', 'lhs'),
        kw='case class data default deriving do else forall foreign hiding if import in infix infixl '
           'infixr instance let mdo module newtype of proc qualified rec then type where',
        ty='Int Integer Float Double Bool Char String Maybe Either IO Functor Applicative Monad Foldable '
           'Traversable Eq Ord Show Read Num Monoid Semigroup Text ByteString',
        bi='putStrLn putStr print getLine map filter foldl foldr head tail length concat zip zipWith '
           'fmap pure return Just Nothing Left Right error undefined id const flip',
        con='True False',
        lc='--', bc=('{-', '-}'), single=False,
    ),
    _lang(
        'ocaml', 'OCaml / ReScript / ReasonML', ('ml', 'mli', 'reason', 're', 'rescript', 'res', 'sml'),
        kw='and as assert asr begin class constraint do done downto else end exception external for fun '
           'function functor if in include inherit initializer land lazy let lor lsl lsr lxor match '
           'method mod module mutable new nonrec object of open or private rec sig struct switch then to '
           'try type val virtual when while with',
        ty='unit bool int float char string bytes list array option result ref exn',
        bi='Some None Ok Error print_endline print_string print_int Printf List Array String Option '
           'Result raise failwith ignore fst snd',
        con='true false',
        lc='//', bc=('(*', '*)'), single=False,
    ),
    _lang(
        'fsharp', 'F# source', ('fs', 'f#', 'fsx', 'fsi'),
        kw='abstract and as assert base begin class default delegate do done downcast downto elif else '
           'end exception extern finally for fun function global if in inherit inline interface internal '
           'lazy let match member module mutable namespace new not null of open or override private '
           'public rec return select static struct then to try type upcast use val void when while with '
           'yield async task seq',
        ty='unit bool byte sbyte int int16 int32 int64 uint float float32 decimal char string obj list '
           'array seq option Result Async Task Map Set',
        bi='printfn printf sprintf Some None Ok Error List Seq Array Map Option Result ignore failwith id',
        con='true false null',
        lc='//', bc=('(*', '*)'), single=False,
    ),
    _lang(
        'elixir', 'Elixir source', ('ex', 'exs'),
        kw='after and case catch cond def defdelegate defexception defguard defguardp defimpl defmacro '
           'defmacrop defmodule defoverridable defp defprotocol defstruct do else end fn for if import '
           'in not or quote raise receive require rescue try unless unquote use when with',
        bi='IO Enum Map List String Tuple Kernel GenServer Supervisor Task Agent Process File Path '
           'Stream Phoenix Ecto inspect puts spawn send',
        con='true false nil __MODULE__ __DIR__ __ENV__',
        lc='#', triple=True, dec=True,
    ),
    _lang(
        'erlang', 'Erlang source', ('erl', 'hrl'),
        kw='after and andalso band begin bnot bor bsl bsr bxor case catch cond div end fun if let maybe '
           'not of or orelse receive rem try when xor',
        bi='io lists maps ets gen_server supervisor spawn self register whereis length hd tl element '
           'tuple_size is_list is_atom is_integer',
        con='true false ok error undefined',
        lc='%', single=False,
    ),
    _lang(
        'clojure', 'Clojure / ClojureScript', ('clj', 'cljs', 'cljc', 'edn'),
        kw='def defn defn- defmacro defmulti defmethod defprotocol defrecord deftype defonce ns require '
           'import use refer let fn if if-let if-not when when-let when-not cond condp case do loop '
           'recur for doseq dotimes try catch finally throw quote var new set! and or not',
        bi='println print prn str format map filter reduce apply comp partial first rest next cons conj '
           'assoc dissoc get get-in assoc-in update update-in merge keys vals count empty? nil? some? '
           'seq vec into range atom swap! reset! deref future promise',
        con='true false nil',
        lc=';', single=False, hyphen=True,
    ),
    _lang(
        'lisp', 'Lisp / Scheme / Racket', ('commonlisp', 'cl', 'elisp', 'emacs-lisp', 'scheme', 'scm', 'racket', 'rkt'),
        kw='define define-syntax defun defmacro defvar defparameter defconstant defstruct defclass '
           'defmethod lambda let let* letrec flet labels if cond case when unless progn begin do dolist '
           'dotimes loop and or not set! setq setf quote quasiquote require provide module match struct '
           'values call/cc',
        bi='car cdr cons list append reverse length map mapcar filter foldl foldr apply funcall eval '
           'display displayln newline print println printf format message equal? eq? null? pair? '
           'number? string? vector hash error',
        con='t nil #t #f #true #false',
        lc=';', bc=('#|', '|#'), single=False, hyphen=True,
    ),
    _lang(
        'elm', 'Elm source', (),
        kw='module exposing import as type alias port if then else case of let in infix where',
        ty='Int Float Bool Char String List Maybe Result Cmd Sub Html Attribute Dict Set Array Task',
        bi='Just Nothing Ok Err Html Browser List Maybe Result String Dict Debug identity always',
        con='True False',
        lc='--', bc=('{-', '-}'),
    ),
    _lang(
        'purescript', 'PureScript source', ('purs',),
        kw='module import as hiding data newtype type class instance derive where let in do ado case of '
           'if then else forall foreign infix infixl infixr',
        ty='Unit Boolean Int Number Char String Array List Maybe Either Effect Aff Record Functor Monad',
        bi='Just Nothing Left Right pure map bind log show identity const',
        con='true false',
        lc='--', bc=('{-', '-}'), single=False,
    ),
    _lang(
        'gleam', 'Gleam source', (),
        kw='as assert auto case const delegate derive echo else fn if implement import let macro opaque '
           'panic pub test todo type use',
        ty='Int Float String Bool BitArray List Result Option Nil Dict Set',
        bi='Ok Error Some None io list string result option int float',
        con='True False Nil',
        lc='//',
    ),
    _lang(
        'prolog', 'Prolog logic program', ('pro',),
        kw='is mod rem not true false fail repeat cut dynamic module use_module discontiguous multifile meta_predicate',
        bi='write writeln nl read format assert asserta assertz retract retractall findall bagof setof '
           'member append length reverse sort atom number var nonvar ground functor arg',
        con='true false',
        lc='%', bc=('/*', '*/'),
    ),
    _lang(
        'lean', 'Lean / Coq / Agda / Idris', ('lean4', 'coq', 'agda', 'idris'),
        kw='def theorem lemma example axiom constant structure class instance inductive coinductive '
           'where extends deriving by fun match with if then else let in do return for while have show '
           'from calc namespace section end open import export variable universe attribute mutual '
           'partial unsafe private protected noncomputable abbrev forall exists Proof Qed Defined '
           'Definition Fixpoint Theorem Lemma Inductive Require Import Module Record data record '
           'postulate interface implementation total',
        ty='Type Prop Sort Set Nat Int Bool String Char List Array Option IO Unit Empty Eq',
        bi='rfl simp rw exact apply intro intros cases induction constructor omega linarith ring decide '
           'trivial assumption reflexivity auto',
        con='true false True False',
        lc='--', bc=('/-', '-/'), single=False,
    ),

    # ---- Shell, CLI & Automation ----
    _lang(
        'bash', 'Bash / Shell script', ('sh', 'zsh', 'shell', 'fish', 'shellscript', 'ksh', 'csh', 'tcsh', 'console', 'terminal'),
        kw='if then elif else fi for in do done while until case esac function select time local export '
           'readonly declare typeset unset return exit break continue shift trap source alias unalias end',
        bi='echo printf read cd pwd ls cp mv rm mkdir rmdir touch chmod chown ln cat tac less more grep '
           'egrep rg sed awk cut tr find xargs curl wget tar gzip unzip git docker kubectl systemctl '
           'journalctl ssh scp rsync sudo dnf apt pacman cargo npm pip python3 test set eval exec '
           'command which head tail sort uniq wc tee kill ps top env basename dirname',
        con='true false',
        lc='#', backtick=True, dollar=True,
    ),
    _lang(
        'powershell', 'PowerShell script', ('ps1', 'pwsh', 'psm1', 'psd1'),
        kw='begin break catch class continue data default do dynamicparam else elseif end enum exit '
           'filter finally for foreach from function if in param process return switch throw trap try '
           'until using while workflow',
        bi='write-host write-output write-error write-warning get-item get-childitem get-content '
           'set-content set-location copy-item move-item remove-item new-item test-path join-path '
           'resolve-path select-object where-object foreach-object sort-object format-table '
           'invoke-webrequest invoke-restmethod start-process stop-process get-process get-service '
           'import-module convertto-json convertfrom-json',
        con='$true $false $null',
        lc='#', bc=('<#', '#>'), dollar=True, ci=True, hyphen=True,
    ),
    _lang(
        'batch', 'Windows Batch / CMD', ('bat', 'cmd', 'dos'),
        kw='echo off on set setlocal endlocal if else not exist defined errorlevel for in do goto call '
           'exit shift pause title color cls start pushd popd cd dir copy xcopy robocopy move del erase '
           'md mkdir rd rmdir ren rename type find findstr where tasklist taskkill timeout choice rem',
        lc='::', lc2='rem ', ci=True,
    ),

    # ---- Data Science, Math & Scientific ----
    _lang(
        'r', 'R statistical language', ('rlang', 'rmd'),
        kw='if else repeat while function for in next break library require source return',
        bi='c list vector matrix array data.frame tibble factor print cat paste paste0 sprintf length '
           'nrow ncol dim names colnames rownames head tail summary str mean median sd var sum min max '
           'range quantile seq rep apply lapply sapply tapply subset merge rbind cbind read.csv '
           'write.csv plot ggplot aes lm glm is.na which',
        con='TRUE FALSE T F NULL NA NaN Inf',
        lc='#', backtick=True,
    ),
    _lang(
        'julia', 'Julia scientific language', ('jl',),
        kw='abstract baremodule begin break catch const continue do else elseif end export finally for '
           'function global if import in isa let local macro module mutable outer primitive quote return '
           'struct try type using where while',
        ty='Any Nothing Missing Bool Int Int8 Int16 Int32 Int64 UInt Float32 Float64 Complex Rational '
           'Char String Symbol Array Vector Matrix Tuple NamedTuple Dict Set Number Real AbstractArray '
           'Function Type',
        bi='println print show display length size push! pop! append! map filter reduce sum prod mean '
           'zeros ones fill rand randn collect range enumerate zip sort sort! typeof eltype convert '
           'error include',
        con='true false nothing missing Inf NaN pi im',
        lc='#', bc=('#=', '=#'), triple=True, backtick=True, dec=True, dollar=True,
    ),
    _lang(
        'matlab', 'MATLAB / Octave', ('octave', 'm'),
        kw='break case catch classdef continue else elseif end events for function global if methods '
           'otherwise parfor persistent properties return spmd switch try while',
        bi='disp fprintf sprintf plot figure xlabel ylabel title legend grid hold subplot zeros ones '
           'eye linspace meshgrid rand randn size length numel reshape transpose inv det eig svd fft '
           'ifft sum mean std min max abs sqrt exp log sin cos tan find sort load save',
        con='true false pi inf Inf nan NaN eps i j',
        lc='%', bc=('%{', '%}'), single=False,
    ),
    _lang(
        'sas', 'SAS analytics language', (),
        kw='data set merge by if then else do end output keep drop rename retain length format informat '
           'label where run quit proc sql select from create table sort means freq print reg glm import '
           'export libname filename options title footnote macro mend let put',
        bc=('/*', '*/'), ci=True,
    ),
    _lang(
        'stata', 'Stata statistical script', (),
        kw='use clear save import export gen generate egen replace drop keep rename label encode decode '
           'destring tostring sort gsort by bysort if in merge append reshape collapse summarize sum '
           'tabulate tab list describe regress reg logit probit xtset xtreg predict esttab local global '
           'foreach forvalues while program end display di quietly capture assert graph twoway scatter',
        c_comments=True, dollar=True,
    ),
    _lang(
        'wolfram', 'Wolfram / Mathematica', ('mathematica', 'wl'),
        kw='Module Block With If Which Switch For While Do Return Break Continue Throw Catch Function '
           'BeginPackage EndPackage Begin End Attributes SetDelayed Rule RuleDelayed',
        bi='Print Plot Plot3D ListPlot Table Map Apply Select Cases Sort Length First Last Rest Part '
           'Take Drop Append Prepend Join Flatten Solve NSolve Simplify FullSimplify Expand Factor '
           'Integrate D Limit Series Sum Sin Cos Exp Log Sqrt MatrixForm Dot Inverse Eigenvalues',
        con='True False Null Pi E I Infinity Indeterminate',
        bc=('(*', '*)'), single=False,
    ),

    # ---- Database, API & Query Languages ----
    _lang(
        'sql', 'SQL query',
        ('sqlite', 'mysql', 'postgres', 'postgresql', 'pgsql', 'tsql', 'plsql', 'pl-sql', 'mssql',
         'mariadb', 'oracle', 'snowflake', 'bigquery', 'duckdb', 'hql', 'hive'),
        kw='select from where join inner left right full outer cross natural on using as and or not in '
           'is like ilike similar between exists distinct order by asc desc nulls first last group '
           'having limit offset fetch union intersect except all insert into values update set delete '
           'returning create replace alter drop truncate table index view materialized schema database '
           'trigger function procedure primary foreign key references unique default check constraint '
           'cascade restrict case when then else end begin commit rollback transaction savepoint with '
           'recursive over partition window grant revoke explain analyze vacuum conflict do nothing if',
        ty='int integer bigint smallint tinyint numeric decimal float double real char varchar nvarchar '
           'text clob blob bytea boolean bool date time timestamp timestamptz interval json jsonb uuid '
           'serial bigserial xml inet',
        bi='count sum avg min max coalesce nullif cast convert lower upper length concat substr '
           'substring trim replace now current_timestamp current_date date_trunc extract row_number '
           'rank dense_rank lag lead json_agg string_agg',
        con='null true false',
        lc='--', lc2='#', bc=('/*', '*/'), backtick=True, ci=True,
    ),
    _lang(
        'graphql', 'GraphQL schema / query', ('gql',),
        kw='query mutation subscription fragment on type interface implements union enum input scalar '
           'extend schema directive repeatable',
        ty='Int Float String Boolean ID',
        con='true false null',
        lc='#', triple=True, dec=True, dollar=True,
    ),
    _lang(
        'cypher', 'Cypher (Neo4j graph query)', ('cql', 'neo4j'),
        kw='match optional where return with order by asc desc skip limit create merge delete detach '
           'set remove on unwind call yield union all as and or xor not in is starts ends contains '
           'distinct case when then else end foreach load csv from index constraint',
        bi='count collect sum avg min max id labels type keys properties nodes relationships length '
           'size coalesce exists shortestpath',
        con='true false null',
        c_comments=True, backtick=True, dollar=True, ci=True,
    ),
    _lang(
        'prisma', 'Prisma schema', (),
        kw='datasource generator model enum type view provider url shadowDatabaseUrl directUrl output previewFeatures',
        ty='String Boolean Int BigInt Float Decimal DateTime Json Bytes',
        bi='autoincrement cuid uuid now env dbgenerated fields references onDelete onUpdate',
        con='true false null Cascade Restrict SetNull',
        c_comments=True, dec=True,
    ),
    _lang(
        'protobuf', 'Protocol Buffers', ('proto', 'proto3', 'proto2'),
        kw='syntax edition package import public weak option message enum service rpc returns stream '
           'oneof map repeated optional required reserved extensions extend to max group',
        ty='double float int32 int64 uint32 uint64 sint32 sint64 fixed32 fixed64 sfixed32 sfixed64 '
           'bool string bytes',
        con='true false',
        c_comments=True,
    ),

    # ---- DevOps, IaC, Build & Server Config ----
    _lang(
        'hcl', 'HCL / Terraform', ('terraform', 'tf', 'tfvars'),
        kw='resource data variable output locals module provider terraform required_providers backend '
           'dynamic content lifecycle provisioner connection moved import check assert for for_each '
           'count in if else depends_on sensitive default description type value source version',
        ty='string number bool list set map object tuple any',
        bi='var local path each self merge concat lookup coalesce join split format jsonencode '
           'jsondecode yamlencode file templatefile try can length toset tolist tomap cidrsubnet',
        con='true false null',
        lc='#', lc2='//', bc=('/*', '*/'), dollar=True,
    ),
    _lang(
        'cmake', 'CMake build script', ('cmakelists',),
        kw='cmake_minimum_required project add_executable add_library target_link_libraries '
           'target_include_directories target_compile_options target_compile_definitions '
           'target_compile_features find_package include include_directories add_subdirectory set unset '
           'option list string file if elseif else endif foreach endforeach while endwhile function '
           'endfunction macro endmacro return message install configure_file enable_testing add_test '
           'fetchcontent_declare fetchcontent_makeavailable',
        con='public private interface static shared module required quiet on off true false and or not '
            'status fatal_error warning cache force',
        lc='#', bc=('#[[', ']]'), dollar=True, ci=True,
    ),
    _lang(
        'nix', 'Nix expression language', (),
        kw='let in with rec inherit if then else assert or import',
        bi="builtins pkgs lib stdenv mkDerivation fetchFromGitHub fetchurl callPackage mkShell map "
           "filter foldl' attrNames toString throw abort",
        con='true false null',
        lc='#', bc=('/*', '*/'), dollar=True,
    ),
    _lang(
        'starlark', 'Starlark / Bazel BUILD', ('bazel', 'bzl', 'buck'),
        kw='and break continue def elif else for if in lambda load not or pass return',
        bi='cc_binary cc_library cc_test py_binary py_library py_test rust_binary rust_library '
           'go_binary go_library java_library filegroup genrule glob select package exports_files '
           'rule attr provider struct depset len range sorted print fail dict list set str int bool',
        con='True False None',
        lc='#', triple=True,
    ),
    _lang(
        'meson', 'Meson build script', (),
        kw='if elif else endif foreach endforeach break continue and or not in',
        bi='project executable library static_library shared_library dependency subdir '
           'include_directories install_headers install_data configure_file custom_target test message '
           'warning error get_option files meson host_machine build_machine',
        con='true false',
        lc='#', triple=True,
    ),
    _lang(
        'nginx', 'Nginx configuration', ('nginxconf',),
        kw='http server location upstream events stream mail types if set return rewrite break listen '
           'server_name root index try_files proxy_pass proxy_set_header proxy_redirect fastcgi_pass '
           'include ssl_certificate ssl_certificate_key ssl_protocols add_header gzip gzip_types '
           'access_log error_log worker_processes worker_connections keepalive_timeout '
           'client_max_body_size allow deny limit_req limit_req_zone',
        con='on off default_server ssl http2 permanent last all',
        lc='#', dollar=True,
    ),
    _lang(
        'apache', 'Apache HTTP config / .htaccess', ('apacheconf', 'htaccess'),
        kw='virtualhost directory files filesmatch location ifmodule servername serveralias '
           'documentroot directoryindex options allowoverride require rewriteengine rewritecond '
           'rewriterule redirect redirectmatch proxypass proxypassreverse proxypreservehost header '
           'setenv setenvif sslengine sslcertificatefile sslcertificatekeyfile errorlog customlog '
           'errordocument addtype addhandler loadmodule listen include',
        con='on off all none granted denied',
        lc='#', ci=True,
    ),

    # ---- Additional Popular Languages ----
    _lang(
        'vala', 'Vala source', (),
        kw='abstract as async base break case catch class const construct continue default delegate '
           'delete do dynamic else enum errordomain extern finally for foreach get if in inline '
           'interface internal is lock namespace new out override owned params private protected public '
           'ref return sealed set signal sizeof static struct switch this throw throws try typeof '
           'unowned using var virtual volatile weak while with yield',
        ty='void bool char uchar short ushort int uint long ulong size_t ssize_t int8 int16 int32 int64 '
           'uint8 uint16 uint32 uint64 float double string Object',
        bi='print stdout stderr GLib Gtk',
        con='true false null',
        c_comments=True,
    ),
    _lang(
        'haxe', 'Haxe source', ('hx',),
        kw='abstract break case cast catch class continue default do dynamic else enum extends extern '
           'final for function if implements import in inline interface macro new operator overload '
           'override package private public return static switch this throw try typedef untyped using '
           'var while',
        ty='Void Bool Int Float String Dynamic Array Map Iterator',
        bi='trace Std Math Reflect Type Sys',
        con='true false null',
        c_comments=True, preproc=True,
    ),
    _lang(
        'apex', 'Salesforce Apex', (),
        kw='abstract activate and as asc begin break bulk by case catch class commit const continue '
           'default delete desc do else end enum extends final finally for from future global group if '
           'implements in insert instanceof interface limit merge new not on or order override private '
           'protected public return rollback select sharing static super switch testmethod this throw '
           'trigger try undelete update upsert virtual webservice when where while with without',
        ty='void Boolean Integer Long Double Decimal String Id Date Datetime Blob Object SObject List '
           'Set Map Account Contact',
        bi='System Database Test Schema JSON Http HttpRequest HttpResponse',
        con='true false null',
        c_comments=True, dec=True, ci=True,
    ),
    _lang(
        'applescript', 'AppleScript', ('scpt',),
        kw='tell end to set copy get if then else repeat with while until times from by in of try on '
           'error return exit continue property global local script application activate run open quit '
           'delay and or not is equal as into using terms considering ignoring',
        bi='display dialog notification do shell log count length path choose',
        con='true false missing null',
        lc='--', lc2='#', bc=('(*', '*)'), ci=True,
    ),
    _lang(
        'autohotkey', 'AutoHotkey script', ('ahk',),
        kw='if else for in while loop until break continue switch case default return try catch finally '
           'throw class extends static global local new super this and or not goto gosub exit exitapp '
           'reload sleep',
        bi='MsgBox Send SendInput Click MouseMove WinActivate WinExist WinWait Run SetTimer HotKey '
           'InputBox FileRead FileAppend RegExMatch StrReplace SubStr StrLen',
        con='true false A_ScriptDir A_Clipboard A_TickCount',
        lc=';', bc=('/*', '*/'), preproc=True, ci=True,
    ),

    # ---- Diagram DSLs ----
    _lang(
        'mermaid', 'Mermaid diagram', ('mmd',),
        kw='graph flowchart sequenceDiagram classDiagram stateDiagram stateDiagram-v2 erDiagram gantt '
           'pie journey gitGraph mindmap timeline quadrantChart xychart-beta subgraph end participant '
           'actor activate deactivate Note loop alt else opt par and critical class classDef style '
           'linkStyle click direction title section LR RL TB TD BT',
        lc='%%',
    ),
    _lang(
        'dot', 'Graphviz DOT diagram', ('graphviz', 'gv'),
        kw='strict graph digraph subgraph node edge rankdir rank label shape style color fillcolor '
           'fontcolor fontname fontsize dir weight splines compound',
        con='LR RL TB BT box circle ellipse diamond record plaintext filled dashed dotted bold rounded true false',
        c_comments=True, lc2='#',
    ),

    # ---- Dedicated-Mode Markup, Styles, Data, Diff & Docs ----
    _lang(
        'html', 'HTML / XML / SVG / Vue / Svelte',
        ('htm', 'xml', 'svg', 'xhtml', 'xsl', 'xslt', 'xaml', 'vue', 'svelte', 'astro',
         'jsp', 'ejs', 'hbs', 'handlebars', 'jinja', 'jinja2', 'twig', 'blade', 'razor'),
        mode='html',
    ),
    _lang(
        'css', 'CSS / SCSS / Sass / Less', ('scss', 'sass', 'less', 'stylus', 'postcss'),
        bc=('/*', '*/'), mode='css',
    ),
    _lang(
        'json', 'JSON / JSONC / JSON5', ('jsonc', 'json5', 'geojson', 'jsonl', 'ndjson'),
        c_comments=True, mode='json',
    ),
    _lang('yaml', 'YAML / Ansible config', ('yml', 'ansible'), lc='#', mode='yaml'),
    _lang(
        'toml', 'TOML / INI / .env / Properties',
        ('ini', 'cfg', 'conf', 'config', 'properties', 'dotenv', 'env', 'systemd',
         'service', 'desktop', 'gitconfig', 'editorconfig'),
        lc='#', lc2=';', mode='toml',
    ),
    _lang('diff', 'Diff / unified patch', ('patch',), mode='diff'),
    _lang(
        'dockerfile', 'Dockerfile / Containerfile', ('docker', 'containerfile'),
        kw='from as run cmd label maintainer expose env add copy entrypoint volume user workdir arg '
           'onbuild stopsignal healthcheck shell',
        lc='#', dollar=True, ci=True, mode='dockerfile',
    ),
    _lang(
        'makefile', 'Makefile / GNU Make', ('make', 'mk', 'gnumake'),
        kw='ifeq ifneq ifdef ifndef else endif include sinclude define endef export unexport override private vpath',
        lc='#', dollar=True, mode='makefile',
    ),
    _lang('latex', 'LaTeX / TeX / BibTeX', ('tex', 'bibtex', 'bib'), lc='%', mode='latex'),
    _lang('http', 'HTTP request / response', ('rest',), mode='http'),
    _lang('markdown', 'Markdown snippet', ('md', 'mdx'), mode='markdown'),

    # Last entry: generic fallback for any other unknown language tag
    _lang(
        'generic', 'Generic code', (),
        kw='if else elif elsif for foreach while do loop return break continue switch match case '
           'default class struct enum interface trait impl type def fn func function sub proc module '
           'package namespace import from export use using include require const let var val mut try '
           'catch except finally throw raise new delete in as is and or not async await yield public '
           'private protected static final abstract override void begin end then',
        con='true false null nil None True False NULL undefined',
        lc='//', lc2='#', bc=('/*', '*/'), backtick=True,
    ),
]

LANG_ALIASES: dict[str, int] = {'': 0}
for _idx, _spec in enumerate(LANG_SPECS):
    LANG_ALIASES[_spec.name] = _idx
    for _alias in _spec.aliases:
        LANG_ALIASES[_alias] = _idx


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
            return ([(0, n, 'comment')] if n else []), SUBSTATE_BLOCK_COMMENT
        tokens.append((0, end + 3, 'comment'))
        i = end + 3
        substate = SUBSTATE_NORMAL

    for match in _HTML_TAG_RE.finditer(text, i):
        m_start = match.start()
        m_end = match.end()
        tok = match.group(0)
        if tok.startswith('<!--'):
            tokens.append((m_start, m_end - m_start, 'comment'))
            if not tok.endswith('-->'):
                return tokens, SUBSTATE_BLOCK_COMMENT
        elif tok.lower().startswith('<!doctype'):
            tokens.append((m_start, m_end - m_start, 'preproc'))
        else:
            tokens.append((m_start, m_end - m_start, 'type'))
            tag_name = _HTML_TAG_NAME_RE.match(tok)
            if tag_name:
                tokens.append((m_start, tag_name.end(), 'keyword'))
            for attr in _HTML_ATTR_RE.finditer(tok):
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
            return ([(0, n, 'comment')] if n else []), SUBSTATE_BLOCK_COMMENT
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
            m = _CSS_AT_RE.match(text, i)
            if m:
                tokens.append((i, m.end() - i, 'keyword'))
                i = m.end()
                continue
        if ch == '#':
            m = _CSS_HEX_RE.match(text, i)
            if m:
                tokens.append((i, m.end() - i, 'number'))
                i = m.end()
                continue
        if ch.isdigit() or (ch == '.' and i + 1 < n and text[i + 1].isdigit()):
            m = _CSS_NUM_RE.match(text, i)
            if m and m.end() > i:
                tokens.append((i, m.end() - i, 'number'))
                i = m.end()
                continue
        if ch.isalpha() or ch in '-_.#':
            m = _CSS_PROP_RE.match(text, i)
            if m:
                tokens.append((i, m.end(1) - i, 'variable'))
                i = m.end(1)
                continue
            m = _CSS_SEL_RE.match(text, i)
            if m:
                tokens.append((i, m.end() - i, 'type'))
                i = m.end()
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
            return ([(0, n, 'comment')] if n else []), SUBSTATE_BLOCK_COMMENT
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
            m = _JSON_NUM_RE.match(text, i)
            if m:
                tokens.append((i, m.end() - i, 'number'))
                i = m.end()
                continue
        if ch.isalpha():
            m = _JSON_CONST_RE.match(text, i)
            if m:
                tokens.append((i, m.end() - i, 'constant'))
                i = m.end()
                continue
        i += 1
    return tokens, substate


def _tokenize_yaml_or_toml(text: str, mode: str):
    tokens = []
    n = len(text)
    stripped = text.lstrip()
    if stripped.startswith('#') or (mode == 'toml' and stripped.startswith(';')):
        return [(n - len(stripped), len(stripped), 'comment')], SUBSTATE_NORMAL
    if mode == 'toml':
        sec = _TOML_SEC_RE.match(text)
        if sec:
            tokens.append((sec.start(2), sec.end(2) - sec.start(2), 'keyword'))
            return tokens, SUBSTATE_NORMAL
    key_match = _YAML_KEY_RE.match(text)
    i = 0
    if key_match:
        tokens.append((key_match.start(2), key_match.end(2) - key_match.start(2), 'variable'))
        i = key_match.end(3)
    while i < n:
        ch = text[i]
        if (ch == '#' or (mode == 'toml' and ch == ';')) and (i == 0 or text[i - 1].isspace()):
            tokens.append((i, n - i, 'comment'))
            break
        if ch in '"\'':
            end = _scan_quoted(text, i, ch)
            tokens.append((i, end - i, 'string'))
            i = end
            continue
        if ch.isdigit() or (ch == '-' and i + 1 < n and text[i + 1].isdigit()):
            m = _YAML_NUM_RE.match(text, i)
            if m:
                tokens.append((i, m.end() - i, 'number'))
                i = m.end()
                continue
        if ch.isalpha():
            m = _YAML_CONST_RE.match(text, i)
            if m:
                tokens.append((i, m.end() - i, 'constant'))
                i = m.end()
                continue
        i += 1
    return tokens, SUBSTATE_NORMAL


def _tokenize_diff(text: str):
    n = len(text)
    if not n:
        return [], SUBSTATE_NORMAL
    if text.startswith(('+++', '---', 'diff ', 'index ')):
        return [(0, n, 'function')], SUBSTATE_NORMAL
    if text.startswith('@@'):
        return [(0, n, 'keyword')], SUBSTATE_NORMAL
    if text.startswith('+'):
        return [(0, n, 'string')], SUBSTATE_NORMAL
    if text.startswith('-'):
        return [(0, n, 'preproc')], SUBSTATE_NORMAL
    return [], SUBSTATE_NORMAL


def _tokenize_dockerfile(text: str, spec: LangSpec):
    n = len(text)
    stripped = text.lstrip()
    if stripped.startswith('#'):
        return [(n - len(stripped), len(stripped), 'comment')], SUBSTATE_NORMAL
    tokens = []
    i = 0
    m = _DOCKER_INST_RE.match(text)
    if m and m.group(2).lower() in spec.keywords:
        tokens.append((m.start(2), m.end(2) - m.start(2), 'keyword'))
        i = m.end(2)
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
        if ch == '$':
            vm = _DOCKER_VAR_RE.match(text, i)
            if vm:
                tokens.append((i, vm.end() - i, 'variable'))
                i = vm.end()
                continue
        i += 1
    return tokens, SUBSTATE_NORMAL


def _tokenize_makefile(text: str, spec: LangSpec):
    n = len(text)
    stripped = text.lstrip()
    if stripped.startswith('#'):
        return [(n - len(stripped), len(stripped), 'comment')], SUBSTATE_NORMAL
    tokens = []
    i = 0
    if not text.startswith('\t'):
        am = _MAKE_ASSIGN_RE.match(text)
        if am:
            tokens.append((am.start(2), am.end(2) - am.start(2), 'variable'))
            i = am.end()
        else:
            tm = _MAKE_TARGET_RE.match(text)
            if tm and not text.startswith('=', tm.end()):
                target = tm.group(1)
                kind = 'preproc' if target.startswith('.') else 'function'
                tokens.append((tm.start(1), len(target), kind))
                i = tm.end(1)
            else:
                dm = _MAKE_DIR_RE.match(text)
                if dm and dm.group(2) in spec.keywords:
                    tokens.append((dm.start(2), dm.end(2) - dm.start(2), 'keyword'))
                    i = dm.end(2)
    while i < n:
        ch = text[i]
        if ch == '#':
            tokens.append((i, n - i, 'comment'))
            break
        if ch == '$':
            vm = _MAKE_VAR_RE.match(text, i)
            if vm:
                tokens.append((i, vm.end() - i, 'variable'))
                i = vm.end()
                continue
        if ch in '"\'':
            end = _scan_quoted(text, i, ch)
            tokens.append((i, end - i, 'string'))
            i = end
            continue
        i += 1
    return tokens, SUBSTATE_NORMAL


def _tokenize_latex(text: str):
    tokens = []
    n = len(text)
    i = 0
    while i < n:
        ch = text[i]
        if ch == '%':
            tokens.append((i, n - i, 'comment'))
            break
        if ch == '\\':
            m = _LATEX_CMD_RE.match(text, i)
            if m:
                tokens.append((i, m.end() - i, 'keyword'))
                i = m.end()
                continue
        if ch == '$':
            j = i + 2 if i + 1 < n and text[i + 1] == '$' else i + 1
            tokens.append((i, j - i, 'preproc'))
            i = j
            continue
        if ch in '{}[]':
            tokens.append((i, 1, 'type'))
        i += 1
    return tokens, SUBSTATE_NORMAL


def _tokenize_http(text: str):
    m = _HTTP_REQ_RE.match(text)
    if m:
        toks = [
            (m.start(1), m.end(1) - m.start(1), 'keyword'),
            (m.start(2), m.end(2) - m.start(2), 'string'),
        ]
        if m.group(3):
            toks.append((m.start(3), m.end(3) - m.start(3), 'type'))
        return toks, SUBSTATE_NORMAL
    m = _HTTP_RESP_RE.match(text)
    if m:
        toks = [
            (m.start(1), m.end(1) - m.start(1), 'type'),
            (m.start(2), m.end(2) - m.start(2), 'number'),
        ]
        if m.group(3):
            toks.append((m.start(3), m.end(3) - m.start(3), 'constant'))
        return toks, SUBSTATE_NORMAL
    m = _HTTP_HDR_RE.match(text)
    if m:
        toks = [(m.start(1), m.end(1) - m.start(1), 'variable')]
        if m.group(3):
            toks.append((m.start(3), m.end(3) - m.start(3), 'string'))
        return toks, SUBSTATE_NORMAL
    return [], SUBSTATE_NORMAL


def _tokenize_markdown_snippet(text: str):
    stripped = text.lstrip()
    if stripped.startswith('#'):
        return [(0, len(text), 'keyword')], SUBSTATE_NORMAL
    if stripped.startswith(('>', '- ', '* ')):
        prefix_len = len(text) - len(stripped) + min(2, len(stripped))
        return [(0, prefix_len, 'type')], SUBSTATE_NORMAL
    tokens = []
    n = len(text)
    i = 0
    while i < n:
        if text[i] == '`':
            end = _scan_quoted(text, i, '`')
            tokens.append((i, end - i, 'string'))
            i = end
            continue
        i += 1
    return tokens, SUBSTATE_NORMAL


def _matches_line_comment(text: str, i: int, pat: str, ci: bool) -> bool:
    if not pat:
        return False
    plen = len(pat)
    if i + plen > len(text):
        return False
    if pat[0].isalpha() and i > 0 and (text[i - 1].isalnum() or text[i - 1] == '_'):
        return False
    if ci:
        return text[i:i + plen].lower() == pat.lower()
    return text.startswith(pat, i)


def tokenize_code_line(text: str, lang_id: int, prev_substate: int = SUBSTATE_NORMAL):
    """Tokenize one line inside a fenced code block.

    Returns (tokens, next_substate) where tokens is a list of (start, length, kind).
    """
    if lang_id <= 0 or lang_id >= len(LANG_SPECS):
        return ([(0, len(text), 'plain')] if text else []), SUBSTATE_NORMAL

    spec = LANG_SPECS[lang_id]
    mode = spec.mode
    if mode != 'code':
        if mode == 'html':
            return _tokenize_html(text, prev_substate)
        if mode == 'css':
            return _tokenize_css(text, prev_substate)
        if mode == 'json':
            return _tokenize_json(text, prev_substate)
        if mode in ('yaml', 'toml'):
            return _tokenize_yaml_or_toml(text, mode)
        if mode == 'diff':
            return _tokenize_diff(text)
        if mode == 'dockerfile':
            return _tokenize_dockerfile(text, spec)
        if mode == 'makefile':
            return _tokenize_makefile(text, spec)
        if mode == 'latex':
            return _tokenize_latex(text)
        if mode == 'http':
            return _tokenize_http(text)
        if mode == 'markdown':
            return _tokenize_markdown_snippet(text)

    tokens = []
    n = len(text)
    i = 0
    substate = prev_substate
    bc_open = spec.block_comment_open
    bc_close = spec.block_comment_close
    has_block = bool(bc_open and bc_close)

    # Continue multiline block comment or triple-quoted string
    if substate == SUBSTATE_BLOCK_COMMENT and has_block:
        end = text.find(bc_close)
        if end == -1:
            return ([(0, n, 'comment')] if n else []), SUBSTATE_BLOCK_COMMENT
        total = end + len(bc_close)
        tokens.append((0, total, 'comment'))
        i = total
        substate = SUBSTATE_NORMAL
    elif substate in (SUBSTATE_PY_TRIPLE_DOUBLE, SUBSTATE_PY_TRIPLE_SINGLE) and spec.triple_strings:
        delim = '"""' if substate == SUBSTATE_PY_TRIPLE_DOUBLE else "'''"
        end = text.find(delim)
        if end == -1:
            return ([(0, n, 'string')] if n else []), substate
        tokens.append((0, end + 3, 'string'))
        i = end + 3
        substate = SUBSTATE_NORMAL

    # Preprocessor directives at start of line
    if i == 0 and spec.c_preproc:
        pre = _PREPROC_RE.match(text)
        if pre:
            tokens.append((pre.start(2), pre.end(2) - pre.start(2), 'preproc'))
            i = pre.end(2)
            directive = re.sub(r'\s+', '', pre.group(2)).lower()
            if directive in ('#include', '#import'):
                hdr = _INCLUDE_HDR_RE.match(text, i)
                if hdr:
                    tokens.append((hdr.start(1), hdr.end(1) - hdr.start(1), 'string'))
                    i = hdr.end(1)

    # Decorators / annotations at start of line
    if i == 0 and spec.decorators:
        dec = _DEC_START_RE.match(text)
        if dec:
            tokens.append((dec.start(2), dec.end(2) - dec.start(2), 'preproc'))
            i = dec.end(2)

    line_comment = spec.line_comment
    line_comment_alt = spec.line_comment_alt
    kw_set = spec.keywords
    type_set = spec.types
    bi_set = spec.builtins
    const_set = spec.constants
    ci = spec.case_insensitive
    ident_re = _HYPHEN_IDENT_RE if spec.hyphen_idents else _IDENT_RE

    while i < n:
        ch = text[i]

        # Check block comment BEFORE line comment so --[[, #=, #[, #[[, ### work cleanly
        if has_block and text.startswith(bc_open, i):
            open_len = len(bc_open)
            end = text.find(bc_close, i + open_len)
            if end == -1:
                tokens.append((i, n - i, 'comment'))
                return tokens, SUBSTATE_BLOCK_COMMENT
            total = end + len(bc_close) - i
            tokens.append((i, total, 'comment'))
            i += total
            continue

        # Line comment (primary or alternate)
        if _matches_line_comment(text, i, line_comment, ci) or _matches_line_comment(text, i, line_comment_alt, ci):
            tokens.append((i, n - i, 'comment'))
            break

        # Inline decorators / builtins (@import in Zig, @override, etc.)
        if spec.decorators and ch == '@':
            dm = _DEC_INLINE_RE.match(text, i)
            if dm:
                tokens.append((i, dm.end() - i, 'preproc'))
                i = dm.end()
                continue

        # Prefixed strings (f"...", r'...', b"""...""")
        if spec.triple_strings and ch in 'fFrRbBuU':
            pref = _PY_PREF_RE.match(text, i)
            if pref:
                q_pos = pref.end()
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

        # Triple-quoted strings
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
            vm = _VAR_RE.match(text, i)
            if vm:
                raw_var = vm.group(0)
                lookup_var = raw_var.lower() if ci else raw_var
                kind = 'constant' if lookup_var in const_set else 'variable'
                tokens.append((i, vm.end() - i, kind))
                i = vm.end()
                continue

        # Numeric literals
        if ch.isdigit() or (ch == '.' and i + 1 < n and text[i + 1].isdigit()):
            nm = _NUM_RE.match(text, i)
            if nm and nm.end() > i:
                tokens.append((i, nm.end() - i, 'number'))
                i = nm.end()
                continue

        # Identifiers / keywords / types / builtins / function calls
        if ch.isalpha() or ch == '_':
            im = ident_re.match(text, i)
            if im:
                word = im.group(0)
                lookup = word.lower() if ci else word
                end = im.end()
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
