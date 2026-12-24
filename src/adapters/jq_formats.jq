# The row formats of jq that jaq-std has not.
def row_cells(quote):
  def refuse: error("@csv and @tsv take an array of strings, numbers, booleans and nulls");
  if isarray | not then refuse end
  | map(if isarray or isobject then refuse
        elif . == null then ""
        elif isstring then quote
        else tostring end);
def @csv: row_cells("\"" + gsub("\""; "\"\"") + "\"") | join(",");
def @tsv: row_cells(gsub("\\\\"; "\\\\") | gsub("\t"; "\\t") | gsub("\r"; "\\r") | gsub("\n"; "\\n")) | join("\t");
