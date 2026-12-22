#include <exile/vfs/vfs.hpp>
#include <algorithm>
#include <cstring>
#include <limits>
#include <set>

namespace exile::vfs {
namespace {
bool beneath(std::string_view path, std::string_view mount) { return mount == "/" || path == mount || (path.size() > mount.size() && path.substr(0, mount.size()) == mount && path[mount.size()] == '/'); }
std::string parent_of(std::string_view p) { auto n=p.find_last_of('/'); return n==0?"/":std::string(p.substr(0,n)); }
}

MemoryFilesystem::MemoryFilesystem(std::size_t limit,std::size_t nodes) : byte_limit_(limit),node_limit_(nodes) { nodes_.emplace("/", Node{Metadata{NodeType::directory,0,0755,0,0,1},{}}); }
Error MemoryFilesystem::check_permissions(const Node& n,const Credentials& c,unsigned req) const { if(c.privileged || c.uid==0) return Error::ok; unsigned shift=c.uid==n.meta.uid?6:(c.gid==n.meta.gid?3:0); return (((n.meta.mode>>shift)&req)==req)?Error::ok:Error::permission_denied; }
Error MemoryFilesystem::create(std::string_view p,NodeType t,std::uint32_t mode,const Credentials& c){ std::lock_guard l(mutex_); if(!supports(t))return Error::unsupported; if(p=="/")return Error::exists; auto par=nodes_.find(parent_of(p)); if(par==nodes_.end())return Error::not_found; if(par->second.meta.type!=NodeType::directory)return Error::not_directory; if(auto e=check_permissions(par->second,c,3);e!=Error::ok)return e; if(nodes_.find(p)!=nodes_.end())return Error::exists; if(nodes_.size()>=node_limit_)return Error::no_space; nodes_.emplace(std::string(p),Node{Metadata{t,0,mode&07777,c.uid,c.gid,next_inode_++},{}}); return Error::ok; }
Error MemoryFilesystem::remove(std::string_view p,bool dir,const Credentials& c){ std::lock_guard l(mutex_); if(p=="/")return Error::permission_denied; auto i=nodes_.find(p); if(i==nodes_.end())return Error::not_found; if((i->second.meta.type==NodeType::directory)!=dir)return dir?Error::not_directory:Error::is_directory; auto par=nodes_.find(parent_of(p)); if(par==nodes_.end())return Error::io; if(auto e=check_permissions(par->second,c,3);e!=Error::ok)return e; auto prefix=std::string(p)+"/"; auto child=nodes_.lower_bound(prefix); if(child!=nodes_.end()&&child->first.compare(0,prefix.size(),prefix)==0)return Error::not_empty; used_-=i->second.data.size(); nodes_.erase(i); return Error::ok; }
Error MemoryFilesystem::stat(std::string_view p,Metadata& m,const Credentials&){ std::lock_guard l(mutex_); auto i=nodes_.find(p); if(i==nodes_.end())return Error::not_found; m=i->second.meta; return Error::ok; }
Error MemoryFilesystem::check_access(std::string_view p,Access a,const Credentials& c){std::lock_guard l(mutex_);auto i=nodes_.find(p);if(i==nodes_.end())return Error::not_found;unsigned req=a==Access::read_only?4u:(a==Access::write_only?2u:(a==Access::execute?1u:6u));return check_permissions(i->second,c,req);}
Error MemoryFilesystem::read(std::string_view p,std::uint64_t off,void* out,std::size_t len,std::size_t& done,const Credentials& c){ std::lock_guard l(mutex_); done=0;if(len&&out==nullptr)return Error::invalid_argument; auto i=nodes_.find(p); if(i==nodes_.end())return Error::not_found; if(i->second.meta.type!=NodeType::regular)return Error::is_directory; if(auto e=check_permissions(i->second,c,4);e!=Error::ok)return e; if(off>=i->second.data.size())return Error::ok; done=std::min<std::size_t>(len,i->second.data.size()-static_cast<std::size_t>(off)); if(done)std::memcpy(out,i->second.data.data()+off,done); return Error::ok; }
Error MemoryFilesystem::write(std::string_view p,std::uint64_t off,const void* data,std::size_t len,std::size_t& done,const Credentials& c){ std::lock_guard l(mutex_); done=0;if(len&&data==nullptr)return Error::invalid_argument; auto i=nodes_.find(p); if(i==nodes_.end())return Error::not_found; if(i->second.meta.type!=NodeType::regular)return Error::is_directory; if(auto e=check_permissions(i->second,c,2);e!=Error::ok)return e; if(len==0)return Error::ok; if(off>std::numeric_limits<std::size_t>::max()||len>std::numeric_limits<std::size_t>::max()-static_cast<std::size_t>(off))return Error::no_space; auto end=static_cast<std::size_t>(off)+len; auto old=i->second.data.size(); if(end>old&&end-old>byte_limit_-std::min(byte_limit_,used_))return Error::no_space; try{i->second.data.resize(std::max(old,end));}catch(...){return Error::no_space;} if(len)std::memcpy(i->second.data.data()+off,data,len); used_+=i->second.data.size()-old; i->second.meta.size=i->second.data.size(); done=len; return Error::ok; }
Error MemoryFilesystem::truncate(std::string_view p,std::uint64_t sz,const Credentials& c){ std::lock_guard l(mutex_); auto i=nodes_.find(p); if(i==nodes_.end())return Error::not_found; if(i->second.meta.type!=NodeType::regular)return Error::is_directory; if(auto e=check_permissions(i->second,c,2);e!=Error::ok)return e; if(sz>std::numeric_limits<std::size_t>::max())return Error::no_space; auto n=static_cast<std::size_t>(sz),old=i->second.data.size(); if(n>old&&n-old>byte_limit_-std::min(byte_limit_,used_))return Error::no_space; try{i->second.data.resize(n);}catch(...){return Error::no_space;} if(n>=old)used_+=n-old;else used_-=old-n; i->second.meta.size=n; return Error::ok; }
Error MemoryFilesystem::rename(std::string_view a,std::string_view b,const Credentials& c){ std::lock_guard l(mutex_); if(a=="/"||beneath(b,a))return Error::invalid_path; auto i=nodes_.find(a); if(i==nodes_.end())return Error::not_found; auto source_parent=nodes_.find(parent_of(a));if(source_parent==nodes_.end())return Error::not_found;if(auto e=check_permissions(source_parent->second,c,3);e!=Error::ok)return e;auto p=nodes_.find(parent_of(b)); if(p==nodes_.end())return Error::not_found; if(p->second.meta.type!=NodeType::directory)return Error::not_directory; if(auto e=check_permissions(p->second,c,3);e!=Error::ok)return e; if(nodes_.find(b)!=nodes_.end())return Error::exists; std::vector<std::pair<std::string,Node>> moving; auto prefix=std::string(a)+"/"; for(auto it=nodes_.lower_bound(prefix);it!=nodes_.end()&&it->first.compare(0,prefix.size(),prefix)==0;++it)moving.emplace_back(it->first,it->second); Node root=i->second; nodes_.erase(i); for(auto& x:moving)nodes_.erase(x.first); nodes_.emplace(std::string(b),std::move(root)); for(auto& x:moving)nodes_.emplace(std::string(b)+x.first.substr(a.size()),std::move(x.second)); return Error::ok; }
Error MemoryFilesystem::enumerate(std::string_view p,std::vector<DirEntry>& out,const Credentials& c){ std::lock_guard l(mutex_); auto i=nodes_.find(p); if(i==nodes_.end())return Error::not_found; if(i->second.meta.type!=NodeType::directory)return Error::not_directory; if(auto e=check_permissions(i->second,c,5);e!=Error::ok)return e; out.clear(); auto prefix=p=="/"?"/":std::string(p)+"/"; for(auto it=nodes_.lower_bound(prefix);it!=nodes_.end()&&it->first.compare(0,prefix.size(),prefix)==0;++it){ auto rest=std::string_view(it->first).substr(prefix.size()); if(rest.find('/')==std::string_view::npos)out.push_back({std::string(rest),it->second.meta}); } return Error::ok; }

Error Vfs::normalize(std::string_view in,std::string_view cwd,std::string& out){ if(in.empty())return Error::invalid_path; if(in.size()>path_max)return Error::path_too_long; std::string joined; if(in.front()=='/')joined=in; else {joined=std::string(cwd); if(joined!="/")joined+='/'; joined+=in;} if(joined.size()>path_max)return Error::path_too_long; std::vector<std::string> parts; std::size_t pos=0; while(pos<joined.size()){while(pos<joined.size()&&joined[pos]=='/')++pos; auto end=joined.find('/',pos); if(end==std::string::npos)end=joined.size(); auto c=std::string_view(joined).substr(pos,end-pos); if(c=="..") {if(!parts.empty())parts.pop_back();} else if(!c.empty()&&c!="."){if(c.size()>component_max)return Error::name_too_long; if(c.find('\0')!=std::string_view::npos)return Error::invalid_path; parts.emplace_back(c);} pos=end;} out="/"; for(std::size_t i=0;i<parts.size();++i){if(i)out+='/';out+=parts[i];} return Error::ok; }
Error Vfs::register_type(std::string t,std::function<std::shared_ptr<Filesystem>()> f){ if(t.empty()||!f)return Error::invalid_path; std::lock_guard l(mutex_); if(types_.find(t)!=types_.end())return Error::exists; types_.emplace(std::move(t),std::move(f)); return Error::ok; }
Error Vfs::register_type(std::string t){ if(t.empty())return Error::invalid_path; std::lock_guard l(mutex_); if(types_.find(t)!=types_.end())return Error::exists; types_.emplace(std::move(t),std::function<std::shared_ptr<Filesystem>()>{}); return Error::ok; }
Error Vfs::mount(std::string_view target,std::string_view type,std::shared_ptr<Filesystem> fs,MountOptions o,const Credentials& c){ if(!c.privileged)return Error::permission_denied; std::string p; if(auto e=normalize(target,"/",p);e!=Error::ok)return e; if(!fs||fs->type()!=type)return Error::invalid_path; if(!fs->supports(NodeType::directory))return Error::not_directory; Metadata root_metadata; if(fs->stat("/",root_metadata,c)!=Error::ok||root_metadata.type!=NodeType::directory)return Error::not_directory; std::lock_guard l(mutex_); if(types_.find(type)==types_.end())return Error::unsupported; if(mounts_.find(p)!=mounts_.end())return Error::busy; if(p!="/"){auto parent=mounts_.end(); for(auto it=mounts_.begin();it!=mounts_.end();++it)if(beneath(p,it->first)&&(parent==mounts_.end()||it->first.size()>parent->first.size()))parent=it; if(parent==mounts_.end())return Error::not_found; auto local=std::string(p.substr(parent->first=="/"?0:parent->first.size())); if(local.empty())local="/"; if(local.front()!='/')local.insert(local.begin(),'/'); Metadata target_meta; auto check=parent->second.fs->stat(local,target_meta,c); if(check!=Error::ok){auto ancestor=parent_of(local);Metadata ancestor_meta;auto ae=parent->second.fs->stat(ancestor,ancestor_meta,c);if(ae==Error::ok&&ancestor_meta.type!=NodeType::directory)return Error::not_directory;return check;} if(target_meta.type!=NodeType::directory)return Error::not_directory;} else if(mounts_.find("/")!=mounts_.end())return Error::busy; mounts_.emplace(p,Mount{p,std::string(type),std::move(fs),o}); return Error::ok; }
Error Vfs::mount_new(std::string_view target,std::string_view type,MountOptions o,const Credentials& c){if(!c.privileged)return Error::permission_denied;std::function<std::shared_ptr<Filesystem>()> factory;{std::lock_guard l(mutex_);auto i=types_.find(type);if(i==types_.end())return Error::unsupported;factory=i->second;if(!factory)return Error::unsupported;}std::shared_ptr<Filesystem> fs;try{fs=factory();}catch(...){return Error::io;}if(!fs)return Error::io;return mount(target,type,std::move(fs),o,c);}
Error Vfs::unmount(std::string_view target,const Credentials& c){ if(!c.privileged)return Error::permission_denied; std::string p; if(auto e=normalize(target,"/",p);e!=Error::ok)return e; std::lock_guard l(mutex_); auto i=mounts_.find(p); if(i==mounts_.end())return Error::not_found; for(auto& m:mounts_)if(m.first!=p&&beneath(m.first,p))return Error::busy; if(beneath(cwd_,p))return Error::busy; for(auto& s:descriptors_)if(s.file&&s.file->fs==i->second.fs)return Error::busy; if(p=="/")return Error::busy; mounts_.erase(i); return Error::ok; }
Error Vfs::resolve(std::string_view path,const Credentials& c,std::shared_ptr<Filesystem>& fs,std::string& local,bool& ro) const { {std::lock_guard l(mutex_);auto best=mounts_.end();for(auto it=mounts_.begin();it!=mounts_.end();++it)if(beneath(path,it->first)&&(best==mounts_.end()||it->first.size()>best->first.size()))best=it;if(best==mounts_.end())return Error::not_found;fs=best->second.fs;ro=best->second.options.read_only;local=std::string(path.substr(best->first=="/"?0:best->first.size()));if(local.empty())local="/";if(local.front()!='/')local.insert(local.begin(),'/');}std::string parent="/";if(auto e=fs->check_access("/",Access::execute,c);e!=Error::ok)return e;std::size_t pos=1;while(pos<local.size()){auto end=local.find('/',pos);if(end==std::string::npos)break;auto component=local.substr(pos,end-pos);if(!component.empty()){if(parent!="/")parent+='/';parent+=component;if(auto e=fs->check_access(parent,Access::execute,c);e!=Error::ok)return e;}pos=end+1;}return Error::ok; }
Error Vfs::normalize_current(std::string_view input,std::string& out) const {
    std::string current;
    std::vector<std::string> mount_roots;
    {
        std::lock_guard l(mutex_);
        current=cwd_;
        for(const auto& entry:mounts_)mount_roots.push_back(entry.first);
    }
    if(input.empty())return Error::invalid_path;
    if(input.size()>path_max)return Error::path_too_long;
    std::string joined;
    if(input.front()=='/')joined=std::string(input);
    else {joined=current;if(joined!="/")joined+='/';joined+=input;}
    if(joined.size()>path_max)return Error::path_too_long;
    std::vector<std::string> parts;
    std::size_t boundary=0;
    auto path_of=[&](){std::string value="/";for(std::size_t i=0;i<parts.size();++i){if(i)value+='/';value+=parts[i];}return value;};
    auto update_boundary=[&](){auto value=path_of();for(const auto& root:mount_roots)if(root==value)boundary=std::max(boundary,parts.size());};
    std::size_t pos=0;
    while(pos<joined.size()){
        while(pos<joined.size()&&joined[pos]=='/')++pos;
        auto end=joined.find('/',pos);if(end==std::string::npos)end=joined.size();
        auto component=std::string_view(joined).substr(pos,end-pos);
        if(component=="..") {if(parts.size()>boundary)parts.pop_back();}
        else if(!component.empty()&&component!="."){
            if(component.size()>component_max)return Error::name_too_long;
            if(component.find('\0')!=std::string_view::npos)return Error::invalid_path;
            parts.emplace_back(component);update_boundary();
        }
        pos=end;
    }
    out=path_of();
    return Error::ok;
}
Error Vfs::set_cwd(std::string_view p,const Credentials& c){std::string n; if(auto e=normalize_current(p,n);e!=Error::ok)return e; Metadata m; if(auto e=stat(n,m,c);e!=Error::ok)return e; if(m.type!=NodeType::directory)return Error::not_directory; std::lock_guard l(mutex_);cwd_=n;return Error::ok;}
std::string Vfs::cwd() const {std::lock_guard l(mutex_);return cwd_;}
Error Vfs::get(Handle h,OpenFile*& f){if(h.slot>=descriptors_.size())return Error::invalid_handle;auto& s=descriptors_[h.slot];if(!s.file)return Error::invalid_handle;if(s.generation!=h.generation)return Error::stale_handle;f=s.file.get();return Error::ok;}
Error Vfs::get(Handle h,const OpenFile*& f) const {if(h.slot>=descriptors_.size())return Error::invalid_handle;auto& s=descriptors_[h.slot];if(!s.file)return Error::invalid_handle;if(s.generation!=h.generation)return Error::stale_handle;f=s.file.get();return Error::ok;}
Error Vfs::open(std::string_view p,OpenOptions o,const Credentials& c,Handle& h){
    if(o.access==Access::execute)return Error::bad_access;
    std::string n;
    if(auto e=normalize_current(p,n);e!=Error::ok)return e;
    std::shared_ptr<Filesystem> fs;
    std::string local;
    bool ro;
    if(auto e=resolve(n,c,fs,local,ro);e!=Error::ok)return e;
    if(ro&&(o.access!=Access::read_only||o.create||o.truncate))return Error::read_only;

    // Revalidate the mount while holding the namespace lock. This prevents an unmount or
    // replacement between resolution and descriptor publication.
    std::unique_lock namespace_lock(mutex_);
    auto active=mounts_.end();
    for(auto it=mounts_.begin();it!=mounts_.end();++it)
        if(beneath(n,it->first)&&(active==mounts_.end()||it->first.size()>active->first.size()))active=it;
    if(active==mounts_.end()||active->second.fs!=fs||active->second.options.read_only!=ro)return Error::not_found;

    // Reserve descriptor capacity before any create/truncate side effect.
    std::size_t slot=0;
    for(;slot<descriptors_.size();++slot)if(!descriptors_[slot].file)break;
    if(slot==descriptors_.size()){
        if(slot>=descriptor_limit)return Error::no_space;
        descriptors_.push_back(Slot{});
    }

    Metadata m;
    auto se=fs->stat(local,m,c);
    if(se==Error::not_found&&o.create){
        auto e=fs->create(local,NodeType::regular,o.mode,c);
        if(e!=Error::ok)return e;
        se=fs->stat(local,m,c);
    }else if(se==Error::ok&&o.create&&o.exclusive)return Error::exists;
    if(se!=Error::ok)return se;
    if(m.type!=NodeType::regular)return Error::is_directory;
    if(auto ae=fs->check_access(local,o.access,c);ae!=Error::ok)return ae;
    if(o.truncate){
        if(o.access==Access::read_only)return Error::bad_access;
        if(auto e=fs->truncate(local,0,c);e!=Error::ok)return e;
        m.size=0;
    }
    auto& descriptor=descriptors_[slot];
    descriptor.file=std::make_shared<OpenFile>(OpenFile{fs,local,o.access,c,o.append?m.size:0,o.append,ro});
    h={static_cast<std::uint32_t>(slot),descriptor.generation};
    return Error::ok;
}
Error Vfs::close(Handle h){std::lock_guard l(mutex_);if(h.slot>=descriptors_.size())return Error::invalid_handle;auto& s=descriptors_[h.slot];if(!s.file)return Error::invalid_handle;if(s.generation!=h.generation)return Error::stale_handle;s.file.reset();++s.generation;if(!s.generation)++s.generation;return Error::ok;}
Error Vfs::read(Handle h,void* b,std::size_t n,std::size_t& done){done=0;if(n&&b==nullptr)return Error::invalid_argument;std::lock_guard l(mutex_);OpenFile* f;auto e=get(h,f);if(e!=Error::ok)return e;if(f->access==Access::write_only)return Error::bad_access;e=f->fs->read(f->path,f->offset,b,n,done,f->credentials);if(e==Error::ok)f->offset+=done;return e;}
Error Vfs::write(Handle h,const void* b,std::size_t n,std::size_t& done){done=0;if(n&&b==nullptr)return Error::invalid_argument;std::lock_guard l(mutex_);OpenFile* f;auto e=get(h,f);if(e!=Error::ok)return e;if(f->access==Access::read_only)return Error::bad_access;if(f->read_only_mount)return Error::read_only;if(f->append){Metadata m;if((e=f->fs->stat(f->path,m,f->credentials))!=Error::ok)return e;f->offset=m.size;}e=f->fs->write(f->path,f->offset,b,n,done,f->credentials);if(e==Error::ok)f->offset+=done;return e;}
Error Vfs::seek(Handle h,std::int64_t off,SeekWhence w,std::uint64_t& result){std::lock_guard l(mutex_);OpenFile* f;auto e=get(h,f);if(e!=Error::ok)return e;Metadata m;if((e=f->fs->stat(f->path,m,f->credentials))!=Error::ok)return e;std::uint64_t base=w==SeekWhence::begin?0:(w==SeekWhence::current?f->offset:m.size);if(off<0){auto magnitude=static_cast<std::uint64_t>(-(off+1))+1;if(magnitude>base)return Error::invalid_path;base-=magnitude;}else{auto add=static_cast<std::uint64_t>(off);if(add>std::numeric_limits<std::uint64_t>::max()-base)return Error::invalid_path;base+=add;}f->offset=base;result=base;return Error::ok;}
Error Vfs::stat(std::string_view p,Metadata& m,const Credentials& c){std::string n;if(auto e=normalize_current(p,n);e!=Error::ok)return e;std::shared_ptr<Filesystem> fs;std::string local;bool ro;if(auto e=resolve(n,c,fs,local,ro);e!=Error::ok)return e;return fs->stat(local,m,c);}
Error Vfs::mkdir(std::string_view p,std::uint32_t mode,const Credentials& c){std::string n;if(auto e=normalize_current(p,n);e!=Error::ok)return e;std::shared_ptr<Filesystem> fs;std::string local;bool ro;if(auto e=resolve(n,c,fs,local,ro);e!=Error::ok)return e;if(ro)return Error::read_only;return fs->create(local,NodeType::directory,mode,c);}
Error Vfs::unlink(std::string_view p,const Credentials& c){std::string n;if(auto e=normalize_current(p,n);e!=Error::ok)return e;std::shared_ptr<Filesystem> fs;std::string local;bool ro;if(auto e=resolve(n,c,fs,local,ro);e!=Error::ok)return e;if(ro)return Error::read_only;return fs->remove(local,false,c);}
Error Vfs::rmdir(std::string_view p,const Credentials& c){std::string n;if(auto e=normalize_current(p,n);e!=Error::ok)return e;std::shared_ptr<Filesystem> fs;std::string local;bool ro;if(auto e=resolve(n,c,fs,local,ro);e!=Error::ok)return e;if(ro)return Error::read_only;return fs->remove(local,true,c);}
Error Vfs::rename(std::string_view a,std::string_view b,const Credentials& c){
    std::string x,y;
    if(auto e=normalize_current(a,x);e!=Error::ok)return e;
    if(auto e=normalize_current(b,y);e!=Error::ok)return e;
    // Keep mount topology stable for the complete rename. Moving a directory that
    // contains a mount point would otherwise leave the mount record attached to
    // an obsolete pathname and make the mounted filesystem unreachable.
    std::lock_guard namespace_lock(mutex_);
    for(const auto& mount:mounts_) {
        if(mount.first!=x && beneath(mount.first,x))return Error::busy;
    }
    auto locate=[&](const std::string& path,std::shared_ptr<Filesystem>& fs,
                    std::string& local,bool& read_only)->Error {
        auto best=mounts_.end();
        for(auto it=mounts_.begin();it!=mounts_.end();++it)
            if(beneath(path,it->first)&&(best==mounts_.end()||it->first.size()>best->first.size()))best=it;
        if(best==mounts_.end())return Error::not_found;
        fs=best->second.fs; read_only=best->second.options.read_only;
        local=path.substr(best->first=="/"?0:best->first.size());
        if(local.empty())local="/";
        if(local.front()!='/')local.insert(local.begin(),'/');
        return Error::ok;
    };
    std::shared_ptr<Filesystem> f1,f2;
    std::string p1,p2; bool r1=false,r2=false;
    if(auto e=locate(x,f1,p1,r1);e!=Error::ok)return e;
    if(auto e=locate(y,f2,p2,r2);e!=Error::ok)return e;
    if(r1||r2)return Error::read_only;
    if(f1!=f2)return Error::unsupported;
    return f1->rename(p1,p2,c);
}
Error Vfs::truncate(std::string_view p,std::uint64_t n,const Credentials& c){std::string x;if(auto e=normalize_current(p,x);e!=Error::ok)return e;std::shared_ptr<Filesystem> f;std::string q;bool ro;if(auto e=resolve(x,c,f,q,ro);e!=Error::ok)return e;if(ro)return Error::read_only;return f->truncate(q,n,c);}
Error Vfs::enumerate(std::string_view p,std::vector<DirEntry>& out,const Credentials& c){std::string x;if(auto e=normalize_current(p,x);e!=Error::ok)return e;std::shared_ptr<Filesystem> f;std::string q;bool ro;if(auto e=resolve(x,c,f,q,ro);e!=Error::ok)return e;return f->enumerate(q,out,c);}
Error Vfs::filesystem_capabilities(std::string_view p,FilesystemCapabilities& out,const Credentials& c) const {std::string n;if(auto e=normalize_current(p,n);e!=Error::ok)return e;std::shared_ptr<Filesystem> fs;std::string local;bool ro;if(auto e=resolve(n,c,fs,local,ro);e!=Error::ok)return e;out=fs->capabilities();if(ro)out.write=out.create=out.remove=out.rename=out.truncate=false;return Error::ok;}
Error Vfs::duplicate(Handle h,Handle& out){std::lock_guard l(mutex_);OpenFile const* f;auto e=get(h,f);if(e!=Error::ok)return e;std::shared_ptr<OpenFile> copy;{copy=descriptors_[h.slot].file;}std::size_t i=0;for(;i<descriptors_.size();++i)if(!descriptors_[i].file)break;if(i==descriptors_.size()){if(i>=descriptor_limit)return Error::no_space;descriptors_.push_back(Slot{});}descriptors_[i].file=std::move(copy);out={static_cast<std::uint32_t>(i),descriptors_[i].generation};return Error::ok;}
void Vfs::close_all(){std::lock_guard l(mutex_);for(auto& s:descriptors_)if(s.file){s.file.reset();++s.generation;if(!s.generation)++s.generation;}}
const char* error_name(Error e) noexcept {switch(e){case Error::ok:return"ok";case Error::invalid_argument:return"invalid_argument";case Error::invalid_path:return"invalid_path";case Error::name_too_long:return"name_too_long";case Error::path_too_long:return"path_too_long";case Error::not_found:return"not_found";case Error::exists:return"exists";case Error::not_directory:return"not_directory";case Error::is_directory:return"is_directory";case Error::not_empty:return"not_empty";case Error::permission_denied:return"permission_denied";case Error::read_only:return"read_only";case Error::invalid_handle:return"invalid_handle";case Error::stale_handle:return"stale_handle";case Error::bad_access:return"bad_access";case Error::unsupported:return"unsupported";case Error::no_space:return"no_space";case Error::busy:return"busy";case Error::io:return"io";case Error::loop:return"loop";}return"unknown";}
} // namespace exile::vfs
