--- Links each call that loads a bundled module to the bundle's copy.
--- @param tree nvelope.transform.Tree
--- @return nvelope.transform.Tree
return function(tree)
  local keys_by_id, link = tree.build.keys_by_id, tree.build.link
  --- @type nvelope.transform.Replacement[]
  local replacements = {}
  --- @type table<string, true>
  local links = {}
  for call, found in pairs(tree:requires()) do
    local module, passed = found.module, found.passed
    local key = module and keys_by_id[module]
    if module and key then
      links[module] = true
      replacements[#replacements + 1] = passed
        and { node = passed, text = ('function(...) return %s end'):format(link(key, '...')) }
        or { node = call, text = link(key, ('%q'):format(module)) }
    end
  end
  local linked = tree:replace(replacements)
  linked.links = links
  return linked
end
