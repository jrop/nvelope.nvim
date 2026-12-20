--- Every dependency operation is a git command, so any host that git can reach
--- works the same way, with the user's own credentials and no API token. `init`
--- also starts each new project's repository here.
local M = {}

--- @alias nvelope.git.RefKind 'tag'|'branch'|'rev'

--- @param msg string
--- @return never
local function die(msg) error('nvl: ' .. msg, 0) end

--- The location git is given for `url`. The manifest and lock keep a path
--- relative to the project, such as `../dep.nvim`, as written, so it holds on
--- any machine with the same folder layout, but a checkout runs git in a
--- temporary folder, so git gets the absolute path. The cwd is the project, so
--- the path is resolved against it.
--- @param url string
--- @return string
local function location(url)
  if not url:match '^%.%.?/' then return url end
  return vim.fs.normalize(vim.fn.fnamemodify(url, ':p'))
end

--- @param argv string[]
--- @param what string names the operation in an error
--- @return string stdout
local function run(argv, what)
  local proc = vim.system(vim.list_extend({ 'git' }, argv)):wait()
  if proc.code ~= 0 then die(('%s: %s'):format(what, vim.trim(proc.stderr or ''))) end
  return proc.stdout or ''
end

--- The newest tag named exactly `vX.Y.Z` or `X.Y.Z`. Tags compare as versions,
--- so `v0.10.0` beats `v0.2.0`; pre-releases are skipped unless named, and so
--- is any other name that holds a version, such as `artifact-v1.0.0`.
--- @param url string
--- @return string
function M.latest_tag(url)
  local stdout =
    run({ 'ls-remote', '--tags', '--refs', location(url) }, 'cannot list tags of ' .. url)
  local best, best_version
  for tag in stdout:gmatch 'refs/tags/(%S+)' do
    local version = vim.version.parse(tag, { strict = true })
    if version and not version.prerelease and (not best_version or version > best_version) then
      best, best_version = tag, version
    end
  end
  if not best then die(('no stable version tag in %s'):format(url)) end
  return best
end

--- @param url string
--- @param branch string
--- @return string commit
function M.branch_head(url, branch)
  local what = ('cannot read branch %s of %s'):format(branch, url)
  local commit = run({ 'ls-remote', location(url), 'refs/heads/' .. branch }, what):match '^(%x+)'
  if not commit then die(('branch %s not found in %s'):format(branch, url)) end
  return commit
end

--- Name the kind of `ref`. A full commit SHA (40 or 64 hex digits) is a rev
--- without asking the remote. Otherwise a tag wins over a branch of the same
--- name, as it does in git.
--- @param url string
--- @param ref string
--- @return nvelope.git.RefKind
function M.ref_kind(url, ref)
  if (#ref == 40 or #ref == 64) and ref:match '^%x+$' then return 'rev' end
  local tag, branch = 'refs/tags/' .. ref, 'refs/heads/' .. ref
  local stdout = run({ 'ls-remote', location(url), tag, branch }, 'cannot list refs of ' .. url)
  local found = {}
  for name in stdout:gmatch '%x+\t(%S+)' do
    found[name] = true
  end
  if found[tag] then return 'tag' end
  if not found[branch] then die(('%s is neither a tag nor a branch of %s'):format(ref, url)) end
  return 'branch'
end

--- Make the cwd a git repository, unless git is missing or the cwd already
--- belongs to a work tree. A project inside another repository (a monorepo, or
--- a dotfiles checkout) is that repository's to track, so a nested one would
--- only hide the project from it.
function M.init_repository()
  if vim.fn.executable 'git' == 0 then return end
  if vim.system({ 'git', 'rev-parse', '--is-inside-work-tree' }):wait().code == 0 then return end
  run({ 'init', '-q' }, 'cannot create a git repository')
end

--- Check out `ref` of `url` into `dir`, and return the commit that is checked
--- out. A tag or branch is fetched by its full ref name at depth 1, because
--- `clone --branch` picks the branch when a tag shares its name. A rev may be
--- any commit, so it needs the full history.
--- @param url string
--- @param kind nvelope.git.RefKind
--- @param ref string
--- @param dir string
--- @return string commit
function M.checkout(url, kind, ref, dir)
  if kind == 'rev' then
    run({ 'clone', '-q', '--no-checkout', location(url), dir }, 'cannot clone ' .. url)
    run({ '-C', dir, 'checkout', '-q', ref }, ('cannot check out %s in %s'):format(ref, url))
  else
    local name = ('refs/%s/%s'):format(kind == 'tag' and 'tags' or 'heads', ref)
    run({ 'init', '-q', dir }, 'cannot create ' .. dir)
    local fetch = { '-C', dir, 'fetch', '-q', '--depth', '1', location(url), name }
    run(fetch, ('cannot fetch %s from %s'):format(name, url))
    run(
      { '-C', dir, 'checkout', '-q', 'FETCH_HEAD' },
      ('cannot check out %s from %s'):format(name, url)
    )
  end
  local commit =
    vim.trim(run({ '-C', dir, 'rev-parse', 'HEAD' }, 'cannot read the checked-out commit'))
  if kind == 'tag' then
    -- A shallow fetch leaves no local tag for `git describe` to find.
    run({ '-C', dir, 'tag', ref }, ('cannot tag %s in %s'):format(ref, dir))
  end
  return commit
end

--- The version and commit of the checkout containing `dir`, or nil when `dir`
--- is outside a git repository.
--- @param dir string
--- @return { version: string, commit: string }?
function M.revision(dir)
  if vim.fn.executable 'git' == 0 then return nil end
  --- @param argv string[]
  --- @return string?
  local function read(argv)
    local proc = vim.system(vim.list_extend({ 'git', '-C', dir }, argv), { text = true }):wait()
    if proc.code ~= 0 then return nil end
    local text = vim.trim(proc.stdout or '')
    return text ~= '' and text or nil
  end
  local commit = read { 'rev-parse', 'HEAD' }
  if not commit then return nil end
  return {
    version = read { 'describe', '--tags', '--always', '--dirty' } or commit:sub(1, 7),
    commit = commit,
  }
end

--- Rename `from`, through git when it tracks the file, so the rename is staged.
--- @param from string
--- @param to string
function M.move(from, to)
  if vim.system({ 'git', 'ls-files', '--error-unmatch', from }):wait().code == 0 then
    run({ 'mv', from, to }, 'cannot move ' .. from)
    return
  end
  local ok, err = os.rename(from, to)
  if not ok then die(('cannot move %s: %s'):format(from, err)) end
end

--- Each line of a tracked file outside `skip` that contains `text`, as
--- `path:line:content`. Outside a repository nothing is tracked, so nothing is
--- found.
--- @param text string
--- @param skip string a directory
--- @return string[]
function M.grep(text, skip)
  local proc = vim.system({ 'git', 'grep', '-n', '-I', '-F', text, '--', '.', ':!' .. skip }):wait()
  return vim.split(vim.trim(proc.stdout or ''), '\n', { trimempty = true })
end

--- The files under `dir` that git tracks although a `.gitignore` ignores
--- them. Outside a repository there are none.
--- @param dir string
--- @return string[]
function M.tracked_ignored(dir)
  local argv = { 'git', 'ls-files', '--cached', '--ignored', '--exclude-standard', '--', dir }
  local proc = vim.system(argv, { text = true }):wait()
  if proc.code ~= 0 then return {} end
  return vim.split(proc.stdout or '', '\n', { trimempty = true })
end

return M
