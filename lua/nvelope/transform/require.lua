--- @class nvelope.transform.LinkSite
--- @field node Node what the link replaces
--- @field link nvelope.linked_text.Link
--- @field passed boolean whether `node` is the `require` that `pcall` gets

--- Links each call that loads a bundled module to the bundle's copy.
--- @param tree nvelope.transform.Tree
--- @return nvelope.linked_text.Text text
--- @return table<string, true> links the module ids it loads
return function(tree)
  local sites = {} --- @type nvelope.transform.LinkSite[]
  local links = {} --- @type table<string, true>
  for call, found in pairs(tree:requires().calls) do
    local module, passed = found.module, found.passed
    local key = module and tree.build.keys_by_id[module]
    if module and key then
      links[module] = true
      sites[#sites + 1] = {
        node = passed or call,
        link = { key = key, args = passed and '...' or ('%q'):format(module) },
        passed = passed ~= nil,
      }
    end
  end
  table.sort(sites, function(a, b) return a.node.start < b.node.start end)

  local text, copied_through = {}, 0 --- @type nvelope.linked_text.Text, integer
  for _, site in ipairs(sites) do
    text[#text + 1] = tree.src:sub(copied_through + 1, site.node.start - 1)
    -- A call over several lines keeps its line breaks, so the lines after it
    -- keep their numbers.
    local breaks = tree:text(site.node):gsub('[^\n]', '')
    text[#text + 1] = breaks .. (site.passed and 'function(...) return ' or '')
    text[#text + 1] = site.link
    if site.passed then text[#text + 1] = ' end' end
    copied_through = site.node.stop
  end
  text[#text + 1] = tree.src:sub(copied_through + 1)
  return text, links
end
