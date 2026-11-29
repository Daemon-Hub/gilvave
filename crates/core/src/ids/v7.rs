use crate::define_id_type;

define_id_type!(UserId, uuid::Uuid::now_v7());
define_id_type!(MessageId, uuid::Uuid::now_v7());
define_id_type!(RefreshTokenId, uuid::Uuid::now_v7());
define_id_type!(SessionId, uuid::Uuid::now_v7());
