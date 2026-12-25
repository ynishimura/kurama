# What jq answers and jaq does not have, or answers in another way.

# jaq's fromjson gives nothing for "" and two values for "1 2".
def every_fromjson: fromjson;
def fromjson: [every_fromjson]
  | if length == 1 then .[0] else error("cannot parse as one JSON value") end;
def tonumber: if isnumber then . else
  fromjson | if isnumber then . else error("cannot parse as number") end end;
def toboolean: if isboolean then . else
  fromjson | if isboolean then . else error("cannot parse as boolean") end end;

def from_entries: reduce (.[] | {
    (.key // .Key // .name // .Name
      | if isstring then . else error("from_entries takes objects with a string as key or name") end):
    (if has("value") then .value else .Value end)
  }) as $x ({}; . + $x);
def with_entries(f): to_entries | map(f) | from_entries;
def join_texts($s): join($s);
def join($s): map(if isboolean or isnumber then tostring else "" + . end) | join_texts($s);
def flatten: [.[] | recurse(arrays[]) | select(isarray | not)];
def flatten($d): [.[] | if isarray and $d > 0 then flatten($d - 1)[] else . end];

def IN(s): any(s == .; .);
def IN(source; s): any(source == s; .);
def INDEX(stream; f): reduce (stream | {(f | tostring): .}) as $x ({}; . + $x);
def INDEX(f): INDEX(.[]; f);

def row_cells(quote):
  def refuse: error("@csv and @tsv take an array of strings, numbers, booleans and nulls");
  if isarray | not then refuse end
  | map(if isarray or isobject then refuse
        elif . == null then ""
        elif isstring then quote
        else tostring end);
def @csv: row_cells("\"" + gsub("\""; "\"\"") + "\"") | join(",");
def @tsv: row_cells(gsub("\\\\"; "\\\\") | gsub("\t"; "\\t") | gsub("\r"; "\\r") | gsub("\n"; "\\n")) | join("\t");
